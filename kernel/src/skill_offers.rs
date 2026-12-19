//! Source-free skill offers and participant-approved records (TECHNICAL 9.2, 9.10).
use crate::{access, manage, state::State, KernelError};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillFile {
    pub path: String,
    pub content: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferedSkill {
    pub name: String,
    pub description: String,
    pub files: Vec<SkillFile>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredSkill {
    pub name: String,
    pub offer: String,
    pub description: String,
    pub digest: String,
    pub rev: u32,
    pub bytes: u32,
    pub stale: bool,
    pub gone: bool,
    #[serde(default)]
    pub uses: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdoptedSkill {
    pub name: String,
    pub offer: OfferedSkill,
    pub digest: String,
    pub rev: u32,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillOfferInfo {
    pub name: String,
    pub description: String,
    pub digest: String,
    pub bytes: u32,
    pub adopted_as: Vec<String>,
}

fn frontmatter(text: &str) -> Option<(String, String)> {
    if !(text.starts_with("---\n") || text.starts_with("---\r\n"))
        || crate::profile::frontmatter_problem(text).is_some()
    {
        return None;
    }
    let (mut name, mut description) = (None, None);
    let mut continuation = false;
    let mut closed = false;
    for raw in text.lines().skip(1) {
        let line = raw.trim_end_matches('\r');
        if line == "---" {
            closed = true;
            break;
        }
        if let Some(value) = line.strip_prefix("name:") {
            name = Some(value.trim().to_owned());
            continuation = false;
        } else if let Some(value) = line.strip_prefix("description:") {
            description = Some(value.trim().to_owned());
            continuation = true;
        } else if continuation && line.starts_with(' ') {
            if let Some(d) = &mut description {
                d.push(' ');
                d.push_str(line.trim());
            }
        }
    }
    if !closed {
        return None;
    }
    Some((name?, description?))
}

pub fn valid(offer: &OfferedSkill) -> bool {
    let n = &offer.name;
    !n.is_empty()
        && n.len() <= 64
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && offer.description.len() <= 256
        && offer
            .description
            .bytes()
            .all(|b| (b' '..=b'~').contains(&b))
        && offer.files.len() == 1
        && offer.files[0].path == "SKILL.md"
        && !offer.files[0].content.is_empty()
        && offer.files[0].content.len() <= 1_048_576
        && frontmatter(&offer.files[0].content)
            .is_some_and(|(name, description)| name == *n && description == offer.description)
}

pub fn digest(offer: &OfferedSkill) -> String {
    let value = serde_json::json!({"name":offer.name,"description":offer.description,
        "files":[{"path":"SKILL.md","content":offer.files[0].content}]});
    access::digest(&serde_json_canonicalizer::to_vec(&value).expect("fixed skill object"))
}

pub fn collect(raw: Vec<OfferedSkill>) -> Result<Vec<(OfferedSkill, String)>, KernelError> {
    let mut total = 0usize;
    for o in &raw {
        total = total
            .saturating_add(o.name.len())
            .saturating_add(o.description.len());
        for f in &o.files {
            total = total
                .saturating_add(f.path.len())
                .saturating_add(f.content.len());
        }
    }
    if total > 4 * 1_048_576 {
        return Err(KernelError::Backend(
            "skill offers collect exceeds 4 MiB".into(),
        ));
    }
    let (mut seen, mut kept) = (HashSet::new(), Vec::new());
    for o in raw {
        if !valid(&o) {
            continue;
        }
        let d = digest(&o);
        if seen.insert((o.name.clone(), d.clone())) {
            kept.push((o, d));
            if kept.len() == 64 {
                break;
            }
        }
    }
    Ok(kept)
}

pub fn index(state: &mut impl State) -> Option<Vec<StoredSkill>> {
    let rows: Vec<StoredSkill> = match state.get("adopted-skills") {
        None => Vec::new(),
        Some(bytes) => serde_json::from_slice(&bytes).ok()?,
    };
    let mut names = HashSet::new();
    (rows.len() <= 64
        && rows.iter().all(|r| {
            !r.name.is_empty()
                && r.name.len() <= 64
                && r.name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !r.offer.is_empty()
                && r.offer.len() <= 64
                && r.offer
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && r.description.len() <= 256
                && r.description.bytes().all(|b| (b' '..=b'~').contains(&b))
                && r.uses.len() <= 256
                && r.uses.iter().all(|u| manage::valid_name(u))
                && names.insert(&r.name)
                && r.rev > 0
                && r.bytes <= 1_048_576
                && r.digest.len() == 64
                && r.digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }))
    .then_some(rows)
}
pub fn put_index(state: &mut impl State, rows: &[StoredSkill]) {
    manage::put(state, "adopted-skills", &rows);
}
pub fn refresh(rows: &mut [StoredSkill], offers: &[(OfferedSkill, String)]) -> bool {
    let mut changed = false;
    for r in rows {
        let named = offers.iter().any(|(o, _)| o.name == r.offer);
        let same = offers
            .iter()
            .any(|(o, d)| o.name == r.offer && *d == r.digest);
        let stale = r.stale || (named && !same);
        let gone = !named;
        changed |= stale != r.stale || gone != r.gone;
        r.stale = stale;
        r.gone = gone;
    }
    changed
}
pub fn current(state: &mut impl State, name: &str) -> Result<AdoptedSkill, KernelError> {
    let row = index(state)
        .ok_or_else(|| manage::refusal("skills", "unreadable adopted skills"))?
        .into_iter()
        .find(|r| r.name == name)
        .ok_or_else(|| manage::refusal("skills", "no such adopted skill"))?;
    if row.stale || row.gone {
        return Err(manage::refusal(
            "skills",
            if row.stale {
                "offer changed"
            } else {
                "no longer offered"
            },
        ));
    }
    let content = String::from_utf8(
        state
            .get(&format!("adopted/{name}"))
            .ok_or_else(|| manage::refusal("skills", "unreadable adopted skill"))?,
    )
    .map_err(|_| manage::refusal("skills", "unreadable adopted skill"))?;
    let offer = OfferedSkill {
        name: row.offer.clone(),
        description: row.description.clone(),
        files: vec![SkillFile {
            path: "SKILL.md".into(),
            content,
        }],
    };
    if !valid(&offer)
        || digest(&offer) != row.digest
        || offer.files[0].content.len() as u32 != row.bytes
    {
        return Err(manage::refusal("skills", "unreadable adopted skill"));
    }
    let record = AdoptedSkill {
        name: row.name,
        offer,
        digest: row.digest,
        rev: row.rev,
    };
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn offer(content: &str) -> OfferedSkill {
        OfferedSkill {
            name: "research".into(),
            description: "Find sources".into(),
            files: vec![SkillFile {
                path: "SKILL.md".into(),
                content: content.into(),
            }],
        }
    }
    #[test]
    fn s576_ac1_skill_record_and_digest() {
        let good = offer("---\nname: research\ndescription: Find sources\n---\nRead carefully.\n");
        assert!(valid(&good));
        assert_eq!(
            digest(&good),
            "d7a6c3a92bd29f76961175ef401cd2475ff7331d94762f1491e96fc4fa2bb7f9"
        ); // AGT-F-2: canonical digest covers the exact approved content
        let mut bad = good.clone();
        bad.description = "Other".into();
        assert!(!valid(&bad));
        assert_ne!(digest(&bad), digest(&good));
        bad = good.clone();
        bad.files[0].path = "../SKILL.md".into();
        assert!(!valid(&bad));
        bad = good.clone();
        bad.files.push(bad.files[0].clone());
        assert!(!valid(&bad));
        assert_eq!(collect(vec![good.clone(), good.clone()]).unwrap().len(), 1);
        assert!(collect(vec![offer(&"a".repeat(4 * 1_048_576 + 1))]).is_err());
        let mut too_big = good.clone();
        too_big.files[0].content.push_str(&"x".repeat(1_048_576));
        assert!(!valid(&too_big));
        let mut long_description = good.clone();
        long_description.description = "x".repeat(257);
        long_description.files[0].content = format!(
            "---\nname: research\ndescription: {}\n---\nRead.\n",
            "x".repeat(257)
        );
        assert!(!valid(&long_description));
        let mut uppercase = offer("---\nname: Research\ndescription: Find sources\n---\nRead.\n");
        uppercase.name = "Research".into();
        assert!(!valid(&uppercase));
        let many: Vec<_> = (0..65)
            .map(|i| {
                let mut item = good.clone();
                item.name = format!("research-{i}");
                item.files[0].content = item.files[0]
                    .content
                    .replace("name: research\n", &format!("name: research-{i}\n"));
                item
            })
            .collect();
        assert_eq!(collect(many).unwrap().len(), 64);
    }
    #[test]
    fn s576_ac2_skill_collect_adopt_stale() {
        let o = offer("---\nname: research\ndescription: Find sources\n---\nOne");
        let d = digest(&o);
        let mut row = StoredSkill {
            name: "mine".into(),
            offer: o.name.clone(),
            description: o.description.clone(),
            digest: d.clone(),
            rev: 1,
            bytes: o.files[0].content.len() as u32,
            stale: false,
            gone: false,
            uses: vec![],
        };
        assert!(!refresh(std::slice::from_mut(&mut row), &[(o.clone(), d)]));
        let mut changed = o;
        changed.files[0].content.push_str(" two");
        assert!(refresh(
            std::slice::from_mut(&mut row),
            &[(changed.clone(), digest(&changed))]
        ));
        assert!(row.stale);
        assert!(!row.gone);
        refresh(std::slice::from_mut(&mut row), &[]);
        assert!(row.gone);
    }
}

use crate::manage::{AccessQuestion, BoundStream, Pending};
use crate::sessions::{Host, Kernel};

fn find_offer(
    offers: &[(OfferedSkill, String)],
    name: &str,
    hash: &str,
) -> Result<OfferedSkill, KernelError> {
    offers
        .iter()
        .find(|(o, d)| o.name == name && d == hash)
        .map(|(o, _)| o.clone())
        .ok_or_else(|| manage::refusal("offer", "no longer offered"))
}
fn collect_from<S: State, H: Host>(
    k: &mut Kernel<S, H>,
) -> Result<Vec<(OfferedSkill, String)>, KernelError> {
    let offers = collect(
        k.host
            .offers_skills()
            .map_err(|e| KernelError::Backend(format!("skill offers collect: {e}")))?,
    )?;
    if let Some(mut rows) = index(&mut k.state) {
        if refresh(&mut rows, &offers) {
            put_index(&mut k.state, &rows);
        }
    }
    Ok(offers)
}
pub fn refresh_uses(state: &mut impl State) {
    let Some(mut rows) = index(state) else {
        return;
    };
    let Some(profiles) = access::index_checked(state) else {
        return;
    };
    let mut changed = false;
    for row in &mut rows {
        let mut uses = Vec::new();
        for profile in &profiles {
            if let Some(raw) = state.get(&format!("profile/{}", profile.name)) {
                if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) {
                    if value
                        .get("skills")
                        .and_then(|v| v.as_array())
                        .is_some_and(|skills| {
                            skills.iter().any(|skill| {
                                skill.get("adopted").and_then(|v| v.as_str())
                                    == Some(row.name.as_str())
                            })
                        })
                    {
                        uses.push(profile.name.clone());
                    }
                }
            }
        }
        if row.uses != uses {
            row.uses = uses;
            changed = true;
        }
    }
    if changed {
        put_index(state, &rows);
    }
}
fn used(state: &mut impl State, name: &str) -> bool {
    // Any unreadable profile may hide a reference; fail closed on deletion.
    let Some(profiles) = access::index_checked(state) else {
        return true;
    };
    profiles.iter().any(|p| {
        let Some(raw) = state.get(&format!("profile/{}", p.name)) else {
            return true;
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) else {
            return true;
        };
        value
            .get("skills")
            .and_then(|v| v.as_array())
            .is_some_and(|skills| {
                skills
                    .iter()
                    .any(|skill| skill.get("adopted").and_then(|v| v.as_str()) == Some(name))
            })
    })
}

impl<S: State, H: Host> Kernel<S, H> {
    pub fn adopted_skills(
        &mut self,
        caller: &str,
        after: Option<&str>,
        max: u32,
    ) -> Result<Vec<StoredSkill>, KernelError> {
        self.lease(caller)?;
        if max == 0 {
            return Err(manage::refusal("max", "must be positive"));
        }
        let mut rows = index(&mut self.state)
            .ok_or_else(|| manage::refusal("skills", "unreadable adopted skills"))?;
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(rows
            .into_iter()
            .filter(|r| after.is_none_or(|a| r.name.as_str() > a))
            .take(max.min(16) as usize)
            .collect())
    }
    pub fn manage_skill_offers(
        &mut self,
        caller: &str,
        after: u32,
        max: u32,
    ) -> Result<Vec<SkillOfferInfo>, KernelError> {
        self.lease(caller)?;
        if max == 0 {
            return Err(manage::refusal("max", "must be positive"));
        }
        let offers = collect_from(self)?;
        let rows = index(&mut self.state)
            .ok_or_else(|| manage::refusal("skills", "unreadable adopted skills"))?;
        Ok(offers
            .into_iter()
            .skip(after as usize)
            .take(max.min(16) as usize)
            .map(|(o, d)| {
                let adopted_as = rows
                    .iter()
                    .filter(|r| r.offer == o.name && r.digest == d)
                    .map(|r| r.name.clone())
                    .collect();
                SkillOfferInfo {
                    name: o.name,
                    description: o.description,
                    digest: d,
                    bytes: o.files[0].content.len() as u32,
                    adopted_as,
                }
            })
            .collect())
    }
    pub fn manage_skill_offer_text(
        &mut self,
        caller: &str,
        offer: &str,
        hash: &str,
    ) -> Result<OfferedSkill, KernelError> {
        self.lease(caller)?;
        find_offer(&collect_from(self)?, offer, hash)
    }
    pub fn manage_adopt_skill(
        &mut self,
        caller: &str,
        offer: &str,
        hash: &str,
        as_name: &str,
    ) -> Result<String, KernelError> {
        let lease = self.lease(caller)?;
        if !as_name.is_empty()
            && as_name.len() <= 64
            && as_name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
        } else {
            return Err(manage::refusal("as", "invalid skill name"));
        }
        let offered = find_offer(&collect_from(self)?, offer, hash)?;
        let rows = index(&mut self.state)
            .ok_or_else(|| manage::refusal("skills", "unreadable adopted skills"))?;
        let old = rows.iter().find(|r| r.name == as_name);
        if old.is_none() && rows.len() >= 64 {
            return Err(manage::refusal("as", "64 skills"));
        }
        if old.is_some_and(|r| r.offer != offer) {
            return Err(manage::refusal("as", "skill belongs to another offer"));
        }
        if old.is_some_and(|r| r.rev == u32::MAX) {
            return Err(manage::refusal("skill", "version limit reached"));
        }
        let base = old.map(|r| r.digest.clone());
        let text = format!("Skill: {as_name}\n{}\nOffered name: {}\nDigest: {hash}\nContent bytes: {}\nwatane does not say which mod offered it",
            base.as_ref().map_or_else(|| "New skill".to_owned(), |d| format!("Replaces {d}")), offered.name, offered.files[0].content.len());
        if text.len() > 4096 {
            return Err(KernelError::TooLarge(text.len() as u64));
        }
        self.question(
            AccessQuestion::SkillStore {
                name: as_name.into(),
                text: text.clone(),
            },
            Pending::SkillAdopt {
                name: as_name.into(),
                offer: offered,
                digest: hash.into(),
                base,
                connection: lease.connection,
                lease_stream: lease.stream,
                text,
            },
        )
    }
    pub fn manage_delete_skill(&mut self, caller: &str, name: &str) -> Result<(), KernelError> {
        let lease = self.lease(caller)?;
        let rows = index(&mut self.state)
            .ok_or_else(|| manage::refusal("skills", "unreadable adopted skills"))?;
        let row = rows
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| manage::refusal("skill", "no such skill"))?;
        if used(&mut self.state, name) {
            return Err(manage::refusal("skill", "a profile uses this skill"));
        }
        self.question(
            AccessQuestion::SkillRemove { name: name.into() },
            Pending::SkillDelete {
                name: name.into(),
                base: row.digest.clone(),
                connection: lease.connection,
                lease_stream: lease.stream,
            },
        )
        .map(|_| ())
    }
    pub(crate) fn skill_on_item(&mut self, pending: Pending) {
        let Some(lease) = manage::read::<BoundStream>(&mut self.state, "manage-lease") else {
            return;
        };
        let (connection, stream_id) = match &pending {
            Pending::SkillAdopt {
                connection,
                lease_stream,
                ..
            }
            | Pending::SkillDelete {
                connection,
                lease_stream,
                ..
            } => (connection, lease_stream),
            _ => return,
        };
        if &lease.connection != connection || &lease.stream != stream_id {
            return;
        }
        match pending {
            Pending::SkillAdopt {
                name,
                offer,
                digest,
                base,
                text,
                ..
            } => {
                if text.len() > 4096 {
                    return;
                }
                let Ok(offers) = collect_from(self) else {
                    return;
                };
                if find_offer(&offers, &offer.name, &digest).ok().as_ref() != Some(&offer) {
                    return;
                }
                let Some(mut rows) = index(&mut self.state) else {
                    return;
                };
                let old = rows.iter().position(|r| r.name == name);
                if old.map(|i| rows[i].digest.clone()) != base || old.is_none() && rows.len() >= 64
                {
                    return;
                }
                if old.is_some_and(|i| rows[i].offer != offer.name) {
                    return;
                }
                let rev = match old {
                    Some(i) => match rows[i].rev.checked_add(1) {
                        Some(r) => r,
                        None => return,
                    },
                    None => 1,
                };
                if self
                    .state
                    .put(
                        &format!("adopted/{name}"),
                        offer.files[0].content.as_bytes().to_vec(),
                    )
                    .is_err()
                {
                    return;
                }
                let row = StoredSkill {
                    name: name.clone(),
                    offer: offer.name,
                    description: offer.description,
                    digest,
                    rev,
                    bytes: offer.files[0].content.len() as u32,
                    stale: false,
                    gone: false,
                    uses: old.map_or_else(Vec::new, |i| rows[i].uses.clone()),
                };
                if let Some(i) = old {
                    rows[i] = row;
                } else {
                    rows.push(row);
                }
                put_index(&mut self.state, &rows);
            }
            Pending::SkillDelete { name, base, .. } => {
                let Some(mut rows) = index(&mut self.state) else {
                    return;
                };
                let Some(i) = rows.iter().position(|r| r.name == name && r.digest == base) else {
                    return;
                };
                if used(&mut self.state, &name) {
                    return;
                }
                rows.remove(i);
                self.state.delete(&format!("adopted/{name}"));
                put_index(&mut self.state, &rows);
            }
            _ => {}
        }
    }
}

impl<S: State, H: Host> Kernel<S, H> {
    pub fn pending_skill_question(&mut self, stream: &str) -> bool {
        let pending = manage::read::<Pending>(&mut self.state, &format!("access-ask/{stream}"));
        let lease = manage::read::<BoundStream>(&mut self.state, "manage-lease");
        match (pending, lease) {
            (
                Some(
                    Pending::SkillAdopt {
                        connection,
                        lease_stream,
                        ..
                    }
                    | Pending::SkillDelete {
                        connection,
                        lease_stream,
                        ..
                    },
                ),
                Some(lease),
            ) => connection == lease.connection && lease_stream == lease.stream,
            _ => false,
        }
    }
}

/// Replace only exact adopted references with the approved single-file record.
/// The original profile bytes remain the profile digest and access authority.
pub fn resolve_json(state: &mut impl State, raw: &str) -> Result<String, KernelError> {
    let mut value: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| manage::refusal("profile", "invalid profile"))?;
    if let Some(skills) = value.get_mut("skills") {
        let skills = skills
            .as_array_mut()
            .ok_or_else(|| manage::refusal("skills", "must be an array"))?;
        for (i, skill) in skills.iter_mut().enumerate() {
            let Some(name) = skill.get("adopted").and_then(|x| x.as_str()) else {
                continue;
            };
            if skill.as_object().is_none_or(|m| m.len() != 1) {
                return Err(manage::refusal(
                    &format!("skills[{i}].adopted"),
                    "an adopted reference has no inline fields",
                ));
            }
            let record = current(state, name).map_err(|error| match error {
                KernelError::Refused(reasons) => {
                    let cause = reasons.first().map(|r| r.reason.as_str()).unwrap_or("unreadable adoption");
                    let recovery = if cause == "no longer offered" { "remove this skill from the profile and allow the profile again, or wait until it is offered again" } else { "adopt it again in the manager, then allow the profile again" };
                    manage::refusal(&format!("skills[{i}].adopted"), &format!("skill `{name}`: {cause}; {recovery}"))
                }
                other => other,
            })?;
            *skill = serde_json::json!({"name": record.offer.name, "files": {"SKILL.md": record.offer.files[0].content}});
        }
    }
    Ok(value.to_string())
}

#[cfg(test)]
mod journey_tests {
    use super::*;
    use crate::state::State;
    use crate::{FakeHost, HostCall, Kernel, MemState};
    fn offer(body: &str) -> OfferedSkill {
        OfferedSkill {
            name: "research".into(),
            description: "Find sources".into(),
            files: vec![SkillFile {
                path: "SKILL.md".into(),
                content: format!("---\nname: research\ndescription: Find sources\n---\n{body}"),
            }],
        }
    }
    fn ready() -> Kernel<MemState, FakeHost> {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k
    }
    #[test]
    fn s576_ac2_host_grant_then_stale_requires_readoption() {
        let mut k = ready();
        k.host.offered_skills.push(offer("First"));
        let row = k.manage_skill_offers("page", 0, 16).unwrap().remove(0);
        assert_eq!(row.adopted_as, Vec::<String>::new());
        assert!(k.adopted_skills("local/c", None, 16).is_err()); // AGT-F-2: lease before collect
        assert_eq!(
            k.manage_adopt_skill("page", "research", &row.digest, "mine")
                .unwrap(),
            "t2"
        );
        assert!(k.state.get("adopted/mine").is_none()); // AGT-F-2: no adoption before the host answer
        assert!(k.host.calls.iter().any(|c| matches!(c,HostCall::AccessAsk { question: crate::manage::AccessQuestion::SkillStore { name, text }, .. } if name == "mine" && text.contains("watane does not say which mod offered it"))));
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        assert_eq!(
            current(&mut k.state, "mine").unwrap().offer.files[0].content,
            offer("First").files[0].content
        );
        k.host.offered_skills[0] = offer("Changed");
        k.manage_skill_offers("page", 0, 16).unwrap();
        assert!(k.adopted_skills("page", None, 16).unwrap()[0].stale);
        assert!(current(&mut k.state, "mine").is_err());
        k.host.offered_skills[0] = offer("First");
        k.manage_skill_offers("page", 0, 16).unwrap();
        assert!(k.adopted_skills("page", None, 16).unwrap()[0].stale); // returned old digest does not clear stale
        k.manage_adopt_skill("page", "research", &row.digest, "mine")
            .unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        assert_eq!(current(&mut k.state, "mine").unwrap().rev, 2);
    }
    #[test]
    fn s576_ac3_skill_reference_access_pin() {
        let mut k = ready();
        k.host.offered_skills.push(offer("First"));
        let hash = k.manage_skill_offers("page", 0, 1).unwrap()[0]
            .digest
            .clone();
        k.manage_adopt_skill("page", "research", &hash, "mine")
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        let profile = r#"{"backend":"claude","skills":[{"adopted":"mine"}]}"#;
        k.manage_put_profile("page", "p", profile).unwrap();
        assert!(k.host.calls.iter().any(|c| matches!(c,HostCall::AccessAsk { question: crate::manage::AccessQuestion::Store { profile, text }, .. } if profile == "p" && text.contains("Skills: mine"))));
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        assert!(!k.may_use("page", "p")); // AGT-F-56: adoption gave no client access
        k.manage_allow("page", "page", "p").unwrap();
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t4");
        assert!(k.may_use("page", "p"));
        let old_session = k.start("page", "k1", "p", "{}", "First").unwrap().value;
        let resolved = resolve_json(&mut k.state, profile).unwrap();
        assert!(resolved.contains("First"));
        k.manage_adopt_skill("page", "research", &hash, "mine")
            .unwrap();
        k.manage_on_item("t5", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t5");
        assert!(!k.may_use("page", "p")); // AGT-F-2: even identical bytes change the pinned revision
        assert!(!k.profiles("page").iter().any(|p| p.name == "p")); // AGT-F-2: changed pins hide the profile too
        k.manage_allow("page", "page", "p").unwrap();
        k.manage_on_item("t6", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t6");
        assert!(k.may_use("page", "p"));
        assert!(k.say("page", &old_session, "k2", "Second").is_err()); // AGT-F-2: session pinned old revision
        assert!(k.manage_delete_skill("page", "mine").is_err());
    }

    #[test]
    fn s576_ac3_readoption_while_allow_waits_grants_no_old_pin() {
        let mut k = ready();
        let o = offer("First");
        let d = digest(&o);
        k.host.offered_skills.push(o);
        k.manage_adopt_skill("page", "research", &d, "mine")
            .unwrap(); // t2
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.manage_put_profile(
            "page",
            "p",
            r#"{"backend":"claude","skills":[{"adopted":"mine"}]}"#,
        )
        .unwrap(); // t3
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        k.manage_allow("page", "page", "p").unwrap(); // t4 proposes revision 1
        k.manage_adopt_skill("page", "research", &d, "mine")
            .unwrap(); // t5
        k.manage_on_item("t5", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t5");
        assert_eq!(current(&mut k.state, "mine").unwrap().rev, 2);
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        assert!(access::entries(&mut k.state, "page").is_none());
        assert!(!k.may_use("page", "p"));
    }

    #[test]
    fn s576_ac10_openai_loop_lists_adopted_skill() {
        let mut k = ready();
        k.host.offered_skills.push(offer("First"));
        let hash = k.manage_skill_offers("page", 0, 1).unwrap()[0]
            .digest
            .clone();
        k.manage_adopt_skill("page", "research", &hash, "mine")
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.manage_put_profile(
            "page",
            "openai-skill",
            r#"{"backend":"openai","model":"gpt-5","skills":[{"adopted":"mine"}]}"#,
        )
        .unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        k.manage_allow("page", "page", "openai-skill").unwrap();
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t4");
        let id = k
            .start(
                "page",
                "k1",
                "openai-skill",
                "{}",
                r#"[{"type":"text","text":"write"}]"#,
            )
            .unwrap()
            .value;
        let rec = crate::record::Record::load(&mut k.state, &id).unwrap();
        assert_eq!(
            String::from_utf8(k.state.get(&format!("skills/{id}/research")).unwrap()).unwrap(),
            offer("First").files[0].content
        );
        assert_eq!(k.loop_load(&id).unwrap().skill_listing.len(), 1);
        let ls = k.loop_for(&rec);
        assert_eq!(ls.skill_listing.len(), 1);
        k.loop_save(&id, &ls).unwrap();
        assert_eq!(k.loop_load(&id).unwrap().skill_listing.len(), 1);
    }
}

#[cfg(test)]
mod upgrade_tests {
    use crate::access::ProfileIndexEntry;
    use crate::state::State;
    use crate::{FakeHost, Kernel, MemState};
    #[test]
    fn s576_ac6_pre_slice_inline_claude_session_keeps_new_work() {
        let mut state = MemState::new();
        let profile = r#"{"backend":"claude","skills":[{"name":"research","files":{"SKILL.md":"---\nname: research\ndescription: Find sources\n---\nOld inline bytes"}}]}"#;
        let digest = crate::access::digest(profile.as_bytes());
        state.put("profile/p", profile.as_bytes().to_vec()).unwrap();
        crate::manage::put(
            &mut state,
            "profiles",
            &vec![ProfileIndexEntry {
                name: "p".into(),
                digest: digest.clone(),
                rev: 1,
                bytes: profile.len() as u32,
                offer: None,
                stale: false,
                gone: false,
            }],
        );
        // Pre-S576 grant has no `skills` member at all.
        state
            .put(
                "access/alice",
                format!(r#"[{{"profile":"p","digest":"{digest}","rev":1}}]"#).into_bytes(),
            )
            .unwrap();
        let mut k = Kernel::new(state, FakeHost::default());
        assert_eq!(
            crate::access::entries(&mut k.state, "alice").unwrap()[0].skills,
            Vec::new()
        );
        let id = k.start("alice", "old", "p", "{}", "First").unwrap().value;
        assert!(k.say("alice", &id, "next", "Second").is_ok()); // AGT-F-2: old inline session continues after upgrade
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;
    use crate::state::State;
    use crate::{FakeHost, HostCall, Kernel, MemState};
    #[test]
    fn regress_s591_gone_text_asks_to_allow_again_only_after_removal() {
        let mut k = allowed_skill();
        let mut rows = index(&mut k.state).unwrap();
        rows[0].gone = true;
        put_index(&mut k.state, &rows);
        let refusals = k.check_named("page", "p", "{}");
        let reason = &refusals[0].reason;
        assert!(reason.contains("no longer offered"), "{refusals:?}");
        assert!(
            reason.contains("remove this skill from the profile and allow the profile again"),
            "#386 P2.5: {reason}"
        );
        rows[0].gone = false;
        put_index(&mut k.state, &rows);
        assert!(
            k.check_named("page", "p", "{}").is_empty(),
            "offered again needs no allow"
        );
        assert!(
            !reason.contains("wait until it is offered again, then allow the profile again"),
            "#386 P2.5: {reason}"
        );
    }
    fn offered(body: &str) -> OfferedSkill {
        OfferedSkill {
            name: "research".into(),
            description: "Find sources".into(),
            files: vec![SkillFile {
                path: "SKILL.md".into(),
                content: format!("---\nname: research\ndescription: Find sources\n---\n{body}"),
            }],
        }
    }
    fn ready() -> Kernel<MemState, FakeHost> {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k
    }
    fn allowed_skill() -> Kernel<MemState, FakeHost> {
        let mut k = ready();
        let o = offered("approved");
        let d = digest(&o);
        k.host.offered_skills.push(o);
        k.manage_adopt_skill("page", "research", &d, "mine")
            .unwrap(); // t2
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.manage_put_profile(
            "page",
            "p",
            r#"{"backend":"claude","skills":[{"adopted":"mine"}]}"#,
        )
        .unwrap(); // t3
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        k.manage_allow("page", "page", "p").unwrap(); // t4
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t4");
        assert!(k.may_use("page", "p"));
        k
    }
    #[test]
    fn s576_ac4_skill_manage_page_lease_and_paged_adoptions() {
        let mut k = ready();
        let mut rows = Vec::new();
        let o = offered("approved");
        let d = digest(&o);
        k.host.offered_skills.push(o.clone());
        for i in 0..17 {
            let name = format!("skill-{i:02}");
            k.state
                .put(
                    &format!("adopted/{name}"),
                    o.files[0].content.as_bytes().to_vec(),
                )
                .unwrap();
            rows.push(StoredSkill {
                name,
                offer: o.name.clone(),
                description: o.description.clone(),
                digest: d.clone(),
                rev: 1,
                bytes: o.files[0].content.len() as u32,
                stale: false,
                gone: false,
                uses: vec![],
            });
        }
        put_index(&mut k.state, &rows);
        assert_eq!(k.adopted_skills("page", None, 100).unwrap().len(), 16);
        assert_eq!(
            k.adopted_skills("page", Some("skill-15"), 16)
                .unwrap()
                .len(),
            1
        );
        let calls = k.host.calls.len();
        assert!(k.manage_skill_offers("local/rogue", 0, 16).is_err());
        assert!(k
            .manage_skill_offer_text("local/rogue", "research", &d)
            .is_err());
        assert!(k
            .manage_adopt_skill("local/rogue", "research", &d, "new")
            .is_err());
        assert!(k.manage_delete_skill("local/rogue", "skill-00").is_err());
        assert_eq!(k.host.calls.len(), calls); // AGT-F-2: no collect for an unleased caller
        assert_eq!(
            k.manage_skill_offer_text("page", "research", &d).unwrap(),
            o
        );
        k.host.connection_id = Some("other".into());
        assert!(k.manage_skill_offers("page", 0, 16).is_err());
        assert_eq!(
            k.host
                .calls
                .iter()
                .filter(|c| matches!(c, HostCall::OffersSkills))
                .count(),
            1
        ); // connection-bound lease makes no collect
    }
    #[test]
    fn s576_ac5_skill_question_rechecks() {
        let mut k = ready();
        k.host.offered_skills.push(offered("old"));
        let d = k.manage_skill_offers("page", 0, 1).unwrap()[0]
            .digest
            .clone();
        k.manage_adopt_skill("page", "research", &d, "mine")
            .unwrap();
        k.host.offered_skills[0] = offered("changed");
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        assert!(k.state.get("adopted/mine").is_none()); // AGT-F-2: late changed bytes cannot be approved
        k.manage_on_ended("t2");
        let newer = digest(&k.host.offered_skills[0]);
        k.manage_adopt_skill("page", "research", &newer, "mine")
            .unwrap();
        k.host.skills_collect_error = Some("host failure".into());
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert!(k.state.get("adopted/mine").is_none()); // host-level error changes no approval
        k.manage_on_ended("t3");
        k.host.skills_collect_error = None;
        k.manage_adopt_skill("page", "research", &newer, "mine")
            .unwrap();
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t4");
        assert!(current(&mut k.state, "mine").is_ok());
        k.manage_delete_skill("page", "mine").unwrap(); // t5
        let profile = r#"{"backend":"claude","skills":[{"adopted":"mine"}]}"#;
        k.manage_put_profile("page", "p", profile).unwrap(); // t6
        k.manage_on_item("t6", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t6");
        k.manage_on_item("t5", &serde_json::json!({"type":"granted"}));
        assert!(current(&mut k.state, "mine").is_ok()); // a profile stored during delete prevents it
        assert!(k.host.calls.iter().any(|c| matches!(c,HostCall::AccessAsk { question: crate::manage::AccessQuestion::SkillRemove { name }, .. } if name == "mine")));
    }

    #[test]
    fn s576_ac5_skill_grant_requires_live_lease_base_and_answer() {
        let mut k = ready();
        let old = offered("old");
        let old_digest = digest(&old);
        k.host.offered_skills.push(old.clone());
        k.manage_adopt_skill("page", "research", &old_digest, "mine")
            .unwrap(); // t2
        k.manage_on_item("t2", &serde_json::json!({"type":"denied"}));
        assert!(k.state.get("adopted/mine").is_none());
        k.manage_on_ended("t2");

        k.manage_adopt_skill("page", "research", &old_digest, "mine")
            .unwrap(); // t3
        manage::put(
            &mut k.state,
            "manage-lease",
            &BoundStream {
                stream: "replacement".into(),
                connection: "c".into(),
            },
        );
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert!(k.state.get("adopted/mine").is_none());
        k.manage_on_ended("t3");

        manage::put(
            &mut k.state,
            "manage-lease",
            &BoundStream {
                stream: "t1".into(),
                connection: "c".into(),
            },
        );
        k.manage_adopt_skill("page", "research", &old_digest, "mine")
            .unwrap(); // t4
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t4");
        assert_eq!(
            current(&mut k.state, "mine").unwrap().offer.files[0].content,
            old.files[0].content
        );

        let changed = offered("changed");
        let changed_digest = digest(&changed);
        k.host.offered_skills[0] = changed.clone();
        k.manage_adopt_skill("page", "research", &changed_digest, "mine")
            .unwrap(); // t5
        let mut rows = index(&mut k.state).unwrap();
        rows[0].digest = changed_digest;
        put_index(&mut k.state, &rows); // another grant replaced the base while this question waited
        k.manage_on_item("t5", &serde_json::json!({"type":"granted"}));
        assert_eq!(
            k.state.get("adopted/mine").unwrap(),
            old.files[0].content.as_bytes()
        );
    }

    #[test]
    fn s576_ac5_transient_collect_error_preserves_existing_standing() {
        let mut k = ready();
        let old = offered("old");
        let d = digest(&old);
        k.host.offered_skills.push(old.clone());
        k.manage_adopt_skill("page", "research", &d, "mine")
            .unwrap(); // t2
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.manage_adopt_skill("page", "research", &d, "mine")
            .unwrap(); // t3
        k.host.skills_collect_error = Some("transient host error".into());
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert_eq!(current(&mut k.state, "mine").unwrap().rev, 1);
        assert!(!index(&mut k.state).unwrap()[0].gone);
    }

    #[test]
    fn s576_ac3_missing_stale_gone_and_unreadable_adoption_refuse_check_and_start() {
        for condition in ["missing", "stale", "gone", "unreadable"] {
            let mut k = allowed_skill();
            match condition {
                "missing" => {
                    k.state.delete("adopted/mine");
                }
                "unreadable" => {
                    k.state
                        .put("adopted/mine", b"wrong bytes".to_vec())
                        .unwrap();
                }
                "stale" | "gone" => {
                    let mut rows = index(&mut k.state).unwrap();
                    if condition == "stale" {
                        rows[0].stale = true;
                    } else {
                        rows[0].gone = true;
                    }
                    put_index(&mut k.state, &rows);
                }
                _ => unreachable!(),
            }
            let refusals = k.check_named("page", "p", "{}");
            assert_eq!(refusals[0].field, "skills[0].adopted", "{condition}");
            assert!(
                refusals[0].reason.contains("skill `mine`"),
                "{condition}: {refusals:?}"
            );
            let cause = match condition {
                "stale" => "offer changed",
                "gone" => "no longer offered",
                _ => "unreadable adopted skill",
            };
            assert!(
                refusals[0]
                    .reason
                    .contains(&format!("skill `mine`: {cause};")),
                "{condition}: {refusals:?}"
            );
            assert!(
                refusals[0].reason.contains(if condition == "gone" {
                    "remove this skill from the profile"
                } else {
                    "adopt it again"
                }),
                "{condition}: {refusals:?}"
            );
            let start = k.start("page", &format!("k-{condition}"), "p", "{}", "work");
            assert!(
                matches!(&start, Err(KernelError::Refused(r)) if r[0].field == "skills[0].adopted"),
                "{condition}: {start:?}"
            );
            assert!(
                !k.host
                    .calls
                    .iter()
                    .any(|c| matches!(c, HostCall::StartProvider { .. })),
                "{condition}"
            );
        }
    }

    #[test]
    fn s576_ac3_resolve_guard_and_overlay_cannot_select_new_adoption() {
        let mut k = allowed_skill();
        let overlay = r#"{"skills+":[{"adopted":"mine"}]}"#;
        assert!(k
            .check_named("page", "p", overlay)
            .iter()
            .any(|r| r.field == "overlay.skills+[0].adopted"));
        assert!(k.start("page", "overlay", "p", overlay, "work").is_err());
        // A legacy entry without skill pins reaches resolve_json as its only guard.
        let mut entries = access::entries(&mut k.state, "page").unwrap();
        entries[0].skills.clear();
        manage::put(&mut k.state, "access/page", &entries);
        k.state.delete("adopted/mine");
        assert_eq!(
            k.check_named("page", "p", "{}")[0].field,
            "skills[0].adopted"
        );
        assert!(
            matches!(k.start("page", "missing", "p", "{}", "work"), Err(KernelError::Refused(ref r)) if r[0].field == "skills[0].adopted")
        );
    }

    #[test]
    fn s576_ac3_reference_grammar_and_offered_profile_cannot_select_adoption() {
        use crate::profile::{grammar_problems, parse_profile};
        let valid = r#"{"skills":[{"adopted":"mine"}]}"#;
        let (parsed, parse_errors) = parse_profile(valid);
        assert!(parse_errors.is_empty());
        assert_eq!(parsed.skills[0].adopted.as_deref(), Some("mine"));
        assert!(grammar_problems(&parsed).is_empty());
        for invalid in [
            r#"{"skills":[{"adopted":"mine","name":"research"}]}"#,
            r#"{"skills":[{"adopted":"Mine"}]}"#,
            r#"{"skills":[{"adopted":"mine","files":{"SKILL.md":"text"}}]}"#,
        ] {
            let (parsed, parse_errors) = parse_profile(invalid);
            assert!(
                !parse_errors.is_empty() || !grammar_problems(&parsed).is_empty(),
                "{invalid}"
            );
        }
        assert!(!manage::valid_profile_text(valid)); // an offered profile cannot name the participant's local adoption
    }

    #[test]
    fn adv_s587_stale_client_learns_unallowed_version_skill_name() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        let o = offered("approved");
        let d = digest(&o);
        k.host.offered_skills.push(o);
        k.manage_adopt_skill("page", "research", &d, "acquisition-plan-q3")
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", r#"{"backend":"claude"}"#)
            .unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        let _ = k.profiles("alice");
        k.manage_allow("page", "alice", "p").unwrap();
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        assert!(k.may_use("alice", "p"));
        k.manage_put_profile(
            "page",
            "p",
            r#"{"backend":"claude","skills":[{"adopted":"acquisition-plan-q3"}]}"#,
        )
        .unwrap();
        k.manage_on_item("t5", &serde_json::json!({"type":"granted"}));
        assert!(!k.may_use("alice", "p"));
        let mut rows = index(&mut k.state).unwrap();
        rows[0].gone = true;
        put_index(&mut k.state, &rows);
        let refusals = k.check_named("alice", "p", "{}");
        let start = k.start("alice", "k1", "p", "{}", "work");
        let text = format!("{refusals:?} {start:?}");
        assert!(
            !text.contains("acquisition-plan-q3"),
            "alice learns the local skill name of a version she was never allowed: {text}"
        );
        assert!(
            !text.contains("no longer offered"),
            "alice learns the adoption standing of an unallowed version: {text}"
        );
    }
}
