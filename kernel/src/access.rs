//! Pinned profile versions (TECHNICAL 9.10). Unreadable state grants nothing.

use crate::state::State;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessEntry {
    pub profile: String,
    pub digest: String,
    pub rev: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<SkillPin>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillPin {
    pub name: String,
    pub digest: String,
    pub rev: u32,
}

pub fn skill_pins(state: &mut impl State, raw: &str) -> Option<Vec<SkillPin>> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let mut pins = Vec::new();
    if let Some(skills) = value.get("skills") {
        for skill in skills.as_array()? {
            if let Some(name) = skill.get("adopted").and_then(|v| v.as_str()) {
                if skill.as_object()?.len() != 1 {
                    return None;
                }
                let a = crate::skill_offers::current(state, name).ok()?;
                pins.push(SkillPin {
                    name: name.into(),
                    digest: a.digest,
                    rev: a.rev,
                });
            }
        }
    }
    pins.sort_by(|a, b| a.name.cmp(&b.name));
    if pins.windows(2).any(|p| p[0].name == p[1].name) {
        return None;
    }
    Some(pins)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferLink {
    pub name: String,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileIndexEntry {
    pub name: String,
    pub digest: String,
    pub rev: u32,
    pub bytes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<OfferLink>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn valid_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn entries(state: &mut impl State, owner: &str) -> Option<Vec<AccessEntry>> {
    let raw = state.get(&format!("access/{owner}"))?;
    let entries: Vec<AccessEntry> = serde_json::from_slice(&raw).ok()?;
    let mut names = HashSet::new();
    (entries.len() <= 64
        && entries.iter().all(|e| {
            !e.profile.is_empty()
                && e.profile.len() <= 64
                && e.profile
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                && valid_digest(&e.digest)
                && e.rev > 0
                && e.skills.len() <= 64
                && e.skills.iter().all(|p| {
                    !p.name.is_empty()
                        && p.name.len() <= 64
                        && p.name
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                        && valid_digest(&p.digest)
                        && p.rev > 0
                })
                && e.skills.windows(2).all(|p| p[0].name < p[1].name)
                && names.insert(&e.profile)
        }))
    .then_some(entries)
}

pub fn index_checked(state: &mut impl State) -> Option<Vec<ProfileIndexEntry>> {
    match state.get("profiles") {
        None => Some(Vec::new()),
        Some(raw) => serde_json::from_slice::<Vec<ProfileIndexEntry>>(&raw).ok(),
    }
    .filter(|rows| {
        let mut names = HashSet::new();
        rows.len() <= 256
            && rows.iter().all(|row| {
                !row.name.is_empty()
                    && row.name.len() <= 64
                    && row
                        .name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && names.insert(&row.name)
                    && valid_digest(&row.digest)
                    && row.rev > 0
                    && row.bytes <= 1_048_576
            })
    })
}

pub fn index(state: &mut impl State) -> Vec<ProfileIndexEntry> {
    index_checked(state).unwrap_or_default()
}

pub fn holds(entry: &AccessEntry, index: &[ProfileIndexEntry]) -> bool {
    index.iter().any(|row| {
        row.name == entry.profile
            && row.digest == entry.digest
            && row.rev == entry.rev
            && !row.stale
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::MemState;
    use crate::{active::Slots, FakeHost, Kernel};

    #[test]
    fn s576_ac3_access_entries_require_sorted_unique_skill_pins() {
        let d = digest(b"approved");
        let pin = |name: &str| SkillPin {
            name: name.into(),
            digest: d.clone(),
            rev: 1,
        };
        let entry = |skills| AccessEntry {
            profile: "p".into(),
            digest: d.clone(),
            rev: 1,
            skills,
        };
        let mut state = MemState::new();
        for skills in [vec![pin("b"), pin("a")], vec![pin("a"), pin("a")]] {
            state
                .put(
                    "access/page",
                    serde_json::to_vec(&vec![entry(skills)]).unwrap(),
                )
                .unwrap();
            assert!(entries(&mut state, "page").is_none());
        }
        state
            .put(
                "access/page",
                serde_json::to_vec(&vec![entry(vec![pin("a"), pin("b")])]).unwrap(),
            )
            .unwrap();
        assert!(entries(&mut state, "page").is_some());
    }

    #[test]
    fn s576_ac3_skill_pins_reject_reference_extra_keys() {
        let mut state = MemState::new();
        let content = "---\nname: research\ndescription: Find sources\n---\nRead.\n";
        let offer = crate::skill_offers::OfferedSkill {
            name: "research".into(),
            description: "Find sources".into(),
            files: vec![crate::skill_offers::SkillFile {
                path: "SKILL.md".into(),
                content: content.into(),
            }],
        };
        crate::manage::put(
            &mut state,
            "adopted-skills",
            &vec![crate::skill_offers::StoredSkill {
                name: "mine".into(),
                offer: "research".into(),
                description: "Find sources".into(),
                digest: crate::skill_offers::digest(&offer),
                rev: 1,
                bytes: content.len() as u32,
                stale: false,
                gone: false,
                uses: vec![],
            }],
        );
        state
            .put("adopted/mine", content.as_bytes().to_vec())
            .unwrap();
        assert_eq!(
            skill_pins(&mut state, r#"{"skills":[{"adopted":"mine"}]}"#)
                .unwrap()
                .len(),
            1
        );
        assert!(skill_pins(
            &mut state,
            r#"{"skills":[{"adopted":"mine"},{"adopted":"mine"}]}"#
        )
        .is_none());
        assert!(skill_pins(
            &mut state,
            r#"{"skills":[{"adopted":"mine","name":"other"}]}"#
        )
        .is_none());
    }

    #[test]
    fn ac2_invalid_index_name_poisoning_refuses_all_rows() {
        let mut state = MemState::new();
        let d = digest(b"profile");
        let rows = serde_json::json!([
            {"name":"valid","digest":d,"rev":1,"bytes":7},
            {"name":"a b","digest":d,"rev":1,"bytes":7}
        ]);
        state
            .put("profiles", serde_json::to_vec(&rows).unwrap())
            .unwrap();
        assert!(index_checked(&mut state).is_none());
    }
    #[test]
    fn val_index_rows_outside_the_bounds_poison_the_index() {
        let d = digest(b"profile");
        let row = |name: &str, digest: &str, rev: u64, bytes: u64| serde_json::json!({"name":name,"digest":digest,"rev":rev,"bytes":bytes});
        let ok = row("p", &d, 1, 7);
        let mut cases = vec![
            vec![ok.clone(), row("", &d, 1, 7)],
            vec![ok.clone(), row(&"x".repeat(65), &d, 1, 7)],
            vec![ok.clone(), row("a b", &d, 1, 7)],
            vec![ok.clone(), row("p", &d, 1, 7)],
            vec![ok.clone(), row("q", &d.to_uppercase(), 1, 7)],
            vec![ok.clone(), row("q", &d, 0, 7)],
            vec![ok.clone(), row("q", &d, 1, 1_048_577)],
        ];
        cases.push((0..257).map(|n| row(&format!("p{n}"), &d, 1, 7)).collect());
        for rows in cases {
            let mut state = MemState::new();
            state
                .put("profiles", serde_json::to_vec(&rows).unwrap())
                .unwrap();
            assert!(index_checked(&mut state).is_none(), "{rows:?}");
        }
        let mut state = MemState::new();
        let edge: Vec<_> = (0..256)
            .map(|n| row(&format!("{n:0>64}"), &d, 1, 1_048_576))
            .collect();
        state
            .put("profiles", serde_json::to_vec(&edge).unwrap())
            .unwrap();
        assert_eq!(index_checked(&mut state).unwrap().len(), 256);
    }
    #[test]
    fn ac1_legacy_and_malformed_entries_grant_nothing() {
        let mut state = MemState::new();
        for value in [
            br#"["p"]"#.as_slice(),
            br#"[{"profile":"p","digest":"ABC","rev":1}]"#,
        ] {
            state.put("access/alice", value.to_vec()).unwrap();
            assert!(entries(&mut state, "alice").is_none());
        }
    }

    #[test]
    fn ac1_entries_require_lowercase_sha256_positive_revision_and_bounded_names() {
        let d = digest(b"profile");
        let mut state = MemState::new();
        for (name, hash, rev) in [
            ("p".to_string(), d.to_uppercase(), 1),
            ("p".to_string(), d[..63].to_string(), 1),
            ("p".to_string(), format!("{d}0"), 1),
            ("p".to_string(), d.clone(), 0),
            ("a b".to_string(), d.clone(), 1),
            ("x".repeat(65), d.clone(), 1),
        ] {
            state
                .put(
                    "access/alice",
                    serde_json::to_vec(&vec![AccessEntry {
                        profile: name,
                        digest: hash,
                        rev,
                        skills: vec![],
                    }])
                    .unwrap(),
                )
                .unwrap();
            assert!(entries(&mut state, "alice").is_none());
        }
    }

    #[test]
    fn ac1_sixty_five_entries_grant_nothing() {
        let mut state = MemState::new();
        let rows: Vec<_> = (0..65)
            .map(|i| AccessEntry {
                profile: format!("p{i}"),
                digest: digest(b"profile"),
                rev: 1,
                skills: vec![],
            })
            .collect();
        state
            .put("access/alice", serde_json::to_vec(&rows).unwrap())
            .unwrap();
        assert!(entries(&mut state, "alice").is_none());
    }

    #[test]
    fn ac1_entry_holds_only_at_the_allowed_version() {
        let digest = digest(b"profile");
        let entry = AccessEntry {
            profile: "p".into(),
            digest: digest.clone(),
            rev: 1,
            skills: vec![],
        };
        let mut row = ProfileIndexEntry {
            name: "p".into(),
            digest,
            rev: 1,
            bytes: 7,
            offer: None,
            stale: false,
            gone: false,
        };
        assert!(holds(&entry, &[row.clone()]));
        row.rev = 2;
        assert!(!holds(&entry, &[row.clone()]));
        row.rev = 1;
        row.stale = true;
        assert!(!holds(&entry, &[row]));
    }

    #[test]
    fn ac1_kernel_refuses_legacy_access_before_reading_profile() {
        let mut state = MemState::new();
        state.put("access/alice", br#"["p"]"#.to_vec()).unwrap();
        Slots {
            boot: 1,
            ..Slots::default()
        }
        .save(&mut state)
        .unwrap();
        let mut kernel = Kernel::new(
            state,
            FakeHost {
                generation: 1,
                ..FakeHost::default()
            },
        );
        assert_eq!(kernel.check_named("alice", "p", "{}")[0].field, "profile");
        assert!(kernel.profiles("alice").is_empty());
        assert_eq!(
            kernel
                .start("alice", "k", "p", "{}", "hi")
                .unwrap_err()
                .code(),
            "refused"
        );
        assert!(!kernel.state.get_keys().iter().any(|key| key == "profile/p"));
    }

    #[test]
    fn ac2_changed_revision_blocks_new_work_even_with_same_bytes() {
        let mut state = MemState::new();
        let profile = br#"{"backend":"claude"}"#;
        let d = digest(profile);
        state.put("profile/p", profile.to_vec()).unwrap();
        state
            .put(
                "profiles",
                serde_json::to_vec(&vec![ProfileIndexEntry {
                    name: "p".into(),
                    digest: d.clone(),
                    rev: 2,
                    bytes: profile.len() as u32,
                    offer: None,
                    stale: false,
                    gone: false,
                }])
                .unwrap(),
            )
            .unwrap();
        state
            .put(
                "access/alice",
                serde_json::to_vec(&vec![AccessEntry {
                    profile: "p".into(),
                    digest: d,
                    rev: 1,
                    skills: vec![],
                }])
                .unwrap(),
            )
            .unwrap();
        Slots {
            boot: 1,
            ..Slots::default()
        }
        .save(&mut state)
        .unwrap();
        let mut kernel = Kernel::new(
            state,
            FakeHost {
                generation: 1,
                ..FakeHost::default()
            },
        );
        assert!(kernel.profiles("alice").is_empty());
        assert_eq!(
            kernel.check_named("alice", "p", "{}")[0].reason,
            "changed since the participant allowed it"
        );
    }

    #[test]
    fn ac2_session_keeps_digest_and_rejects_later_version() {
        let mut state = MemState::new();
        let profile = br#"{"backend":"claude","ask":true}"#;
        let d = digest(profile);
        state.put("profile/p", profile.to_vec()).unwrap();
        let row = ProfileIndexEntry {
            name: "p".into(),
            digest: d.clone(),
            rev: 1,
            bytes: profile.len() as u32,
            offer: None,
            stale: false,
            gone: false,
        };
        state
            .put("profiles", serde_json::to_vec(&vec![row.clone()]).unwrap())
            .unwrap();
        state
            .put(
                "access/alice",
                serde_json::to_vec(&vec![AccessEntry {
                    profile: "p".into(),
                    digest: d.clone(),
                    rev: 1,
                    skills: vec![],
                }])
                .unwrap(),
            )
            .unwrap();
        Slots {
            boot: 1,
            ..Slots::default()
        }
        .save(&mut state)
        .unwrap();
        let mut kernel = Kernel::new(
            state,
            FakeHost {
                generation: 1,
                ..FakeHost::default()
            },
        );
        let id = kernel.start("alice", "k", "p", "{}", "hi").unwrap().value;
        let rec = crate::Record::load(&mut kernel.state, &id).unwrap();
        assert_eq!(rec.profile_digest.as_deref(), Some(d.as_str()));
        let mut newer = row;
        newer.rev = 2;
        kernel
            .state
            .put("profiles", serde_json::to_vec(&vec![newer]).unwrap())
            .unwrap();
        assert_eq!(
            kernel.say("alice", &id, "next", "hi").unwrap_err().code(),
            "refused"
        );
    }

    #[test]
    fn ac3_only_eligible_caller_registers() {
        let mut kernel = Kernel::new(MemState::new(), FakeHost::default());
        kernel.profiles("page");
        kernel.check_named("agent:tool", "p", "{}");
        kernel.profiles("local/factory");
        kernel.check_named("local/factory", "p", "{}");
        let clients: Vec<String> =
            serde_json::from_slice(&kernel.state.get("clients").unwrap()).unwrap();
        assert_eq!(clients, vec!["local/factory"]);
    }
    #[test]
    fn ac3_client_list_stops_at_sixty_four() {
        let mut kernel = Kernel::new(MemState::new(), FakeHost::default());
        for n in 0..65 {
            kernel.profiles(&format!("local/c{n}"));
        }
        let clients: Vec<String> =
            serde_json::from_slice(&kernel.state.get("clients").unwrap()).unwrap();
        assert_eq!(clients.len(), 64);
        assert!(!clients.contains(&"local/c64".to_string()));
    }

    #[test]
    fn ac3_client_identity_over_128_bytes_is_not_registered() {
        let mut kernel = Kernel::new(MemState::new(), FakeHost::default());
        let too_long = format!("local/{}", "x".repeat(123));
        assert_eq!(too_long.len(), 129);
        kernel.check_named(&too_long, "p", "{}");
        assert!(kernel.state.get("clients").is_none());
        let at_limit = format!("local/{}", "x".repeat(122));
        kernel.profiles(&at_limit);
        let clients: Vec<String> =
            serde_json::from_slice(&kernel.state.get("clients").unwrap()).unwrap();
        assert_eq!(clients, vec![at_limit]);
    }

    // Mutants: in `index_checked`, each row bound deleted or loosened one at a time that the
    // val_ test above does not show: a digest of 63 or 65 bytes or with a non-hex letter, a
    // name byte outside `[A-Za-z0-9._-]`, malformed JSON, and the edges that must stay valid.
    #[test]
    fn s179_ac6_index_digest_and_name_grammar_edges() {
        let d = digest(b"profile");
        let put_rows = |rows: serde_json::Value| {
            let mut state = MemState::new();
            state
                .put("profiles", serde_json::to_vec(&rows).unwrap())
                .unwrap();
            state
        };
        let row = |name: &str, digest: &str| serde_json::json!({"name":name,"digest":digest,"rev":1,"bytes":7});
        for bad in [
            d[..63].to_string(),
            format!("{d}0"),
            format!("g{}", &d[1..]),
            String::new(),
        ] {
            let mut state = put_rows(serde_json::json!([row("p", &bad)]));
            assert!(index_checked(&mut state).is_none(), "{bad}");
        }
        for bad in ["a/b", "a b", "é", "a\n", "a:b"] {
            let mut state = put_rows(serde_json::json!([row(bad, &d)]));
            assert!(index_checked(&mut state).is_none(), "{bad:?}");
        }
        let mut state = put_rows(serde_json::json!([
            row("A.b_c-9", &d),
            row(&"z".repeat(64), &d)
        ]));
        assert_eq!(index_checked(&mut state).unwrap().len(), 2);
        assert_eq!(index(&mut state).len(), 2);
        let mut state = MemState::new();
        state.put("profiles", b"not json".to_vec()).unwrap();
        assert!(index_checked(&mut state).is_none());
        assert!(index(&mut state).is_empty());
        let mut state = MemState::new();
        assert!(index_checked(&mut state).unwrap().is_empty());
    }

    // Mutants: `holds` `row.name == entry.profile` or `row.digest == entry.digest` deleted or
    // inverted.
    #[test]
    fn s179_ac6_holds_needs_the_same_name_and_digest() {
        let d = digest(b"profile");
        let entry = AccessEntry {
            profile: "p".into(),
            digest: d.clone(),
            rev: 1,
            skills: vec![],
        };
        let row = |name: &str, digest: &str| ProfileIndexEntry {
            name: name.into(),
            digest: digest.into(),
            rev: 1,
            bytes: 7,
            offer: None,
            stale: false,
            gone: false,
        };
        assert!(holds(&entry, &[row("q", &d), row("p", &d)]));
        assert!(!holds(&entry, &[row("q", &d)]));
        assert!(!holds(&entry, &[row("p", &digest(b"other"))]));
        assert!(!holds(&entry, &[]));
    }

    // Mutants: in `entries`, the 64-entry bound `<=` to `<`, the 64-byte name bound, the name
    // grammar, the duplicate check, the lowercase-hex check and the `rev > 0` check.
    #[test]
    fn s179_ac6_entries_edges_stay_valid_and_duplicates_poison() {
        let d = digest(b"profile");
        let entry = |name: &str, digest: &str, rev: u32| AccessEntry {
            profile: name.into(),
            digest: digest.into(),
            rev,
            skills: vec![],
        };
        let mut state = MemState::new();
        let put = |state: &mut MemState, rows: &Vec<AccessEntry>| {
            state
                .put("access/alice", serde_json::to_vec(rows).unwrap())
                .unwrap();
        };
        let mut rows: Vec<_> = (0..63).map(|n| entry(&format!("p{n}"), &d, 1)).collect();
        rows.push(entry(&format!("A.b_c-{}", "9".repeat(57)), &d, u32::MAX));
        put(&mut state, &rows);
        assert_eq!(entries(&mut state, "alice").unwrap().len(), 64);
        put(&mut state, &vec![entry("p", &d, 1), entry("p", &d, 2)]);
        assert!(entries(&mut state, "alice").is_none());
        put(&mut state, &vec![entry("", &d, 1)]);
        assert!(entries(&mut state, "alice").is_none());
        put(&mut state, &vec![entry("a:b", &d, 1)]);
        assert!(entries(&mut state, "alice").is_none());
        put(&mut state, &vec![entry("p", &format!("g{}", &d[1..]), 1)]);
        assert!(entries(&mut state, "alice").is_none());
        assert!(entries(&mut state, "nobody").is_none());
    }
}
