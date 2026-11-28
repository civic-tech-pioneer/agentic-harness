//! Collected profile offers (TECHNICAL 9.10).

use crate::access::{self, OfferLink};
use crate::error::KernelError;
use crate::manage::{self, AccessQuestion, OfferedProfile, Pending};
use crate::sessions::{Host, Kernel};
use crate::state::State;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferInfo {
    pub name: String,
    pub description: String,
    pub digest: String,
    pub bytes: u32,
    pub adopted_as: Vec<String>,
}

fn collect(raw: Vec<OfferedProfile>) -> Vec<(OfferedProfile, String)> {
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    for offer in raw {
        if !manage::valid_name(&offer.name)
            || offer.description.len() > 256
            || offer.profile.len() > 65_536
            || !manage::valid_profile_text(&offer.profile)
        {
            continue;
        }
        let digest = access::digest(offer.profile.as_bytes());
        if seen.insert((offer.name.clone(), digest.clone())) {
            kept.push((offer, digest));
            if kept.len() == 64 {
                break;
            }
        }
    }
    kept
}

impl<S: State, H: Host> Kernel<S, H> {
    pub fn manage_offers(
        &mut self,
        caller: &str,
        after: u32,
        max: u32,
    ) -> Result<Vec<OfferInfo>, KernelError> {
        self.lease(caller)?;
        if max == 0 {
            return Err(manage::refusal("max", "must be positive"));
        }
        let offers = collect(self.host.offers_profiles());
        let mut index = access::index(&mut self.state);
        let mut changed = false;
        for row in &mut index {
            let Some(link) = &row.offer else {
                continue;
            };
            let same = offers
                .iter()
                .any(|(o, d)| o.name == link.name && d == &link.digest);
            let named = offers.iter().any(|(o, _)| o.name == link.name);
            let stale = row.stale || (named && !same);
            let gone = !named;
            if row.stale != stale || row.gone != gone {
                row.stale = stale;
                row.gone = gone;
                changed = true;
            }
        }
        if changed {
            manage::put(&mut self.state, "profiles", &index);
        }
        Ok(offers
            .into_iter()
            .skip(after as usize)
            .take(max.min(16) as usize)
            .map(|(o, digest)| {
                let adopted_as = index
                    .iter()
                    .filter(|row| {
                        row.offer
                            .as_ref()
                            .is_some_and(|link| link.name == o.name && link.digest == digest)
                    })
                    .map(|row| row.name.clone())
                    .collect();
                OfferInfo {
                    name: o.name,
                    description: o.description,
                    digest,
                    bytes: o.profile.len() as u32,
                    adopted_as,
                }
            })
            .collect())
    }

    pub fn manage_offer_text(
        &mut self,
        caller: &str,
        offer: &str,
        digest: &str,
    ) -> Result<String, KernelError> {
        self.lease(caller)?;
        collect(self.host.offers_profiles())
            .into_iter()
            .find(|(o, d)| o.name == offer && d == digest)
            .map(|(o, _)| o.profile)
            .ok_or_else(|| manage::refusal("offer", "no longer offered"))
    }

    pub fn manage_adopt(
        &mut self,
        caller: &str,
        offer: &str,
        digest: &str,
        as_name: &str,
    ) -> Result<String, KernelError> {
        self.lease(caller)?;
        if !manage::valid_name(as_name) {
            return Err(manage::refusal("as", "invalid profile name"));
        }
        let text = collect(self.host.offers_profiles())
            .into_iter()
            .find(|(o, d)| o.name == offer && d == digest)
            .map(|(o, _)| o.profile)
            .ok_or_else(|| manage::refusal("offer", "no longer offered"))?;
        let index = access::index_checked(&mut self.state)
            .ok_or_else(|| manage::refusal("profile", "unreadable profile index"))?;
        let old = index.iter().find(|row| row.name == as_name);
        if old.is_some_and(|row| row.offer.as_ref().is_none_or(|link| link.name != offer)) {
            return Err(manage::refusal("as", "profile belongs to another offer"));
        }
        if old.is_none() && index.len() >= 256 {
            return Err(manage::refusal("as", "256 profiles"));
        }
        if old.is_some_and(|row| row.rev == u32::MAX) {
            return Err(manage::refusal("profile", "version limit reached"));
        }
        let mut summary = manage::reach(&text, None)?;
        if old.is_some() {
            let next = manage::field_digests(&text)
                .ok_or_else(|| manage::refusal("profile", "invalid profile"))?;
            let previous = self
                .state
                .get(&format!("profile/{as_name}"))
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .and_then(|s| manage::field_digests(&s));
            let fields = manage::changed_fields(previous.as_ref(), &next);
            if !fields.is_empty() {
                summary.push_str(&format!("\nChanged: {}", fields.join(", ")));
            }
        } else {
            summary.push_str("\nNew profile");
        }
        summary.push_str("\nAdopted from an offer; watane does not say which mod offered it");
        if summary.len() > 4096 {
            return Err(manage::refusal("profile", "too wide to show"));
        }
        self.question(
            AccessQuestion::Store {
                profile: as_name.into(),
                text: summary,
            },
            Pending::Store {
                profile: as_name.into(),
                digest: digest.into(),
                base: old.map(|row| row.digest.clone()),
                text,
                offer: Some(OfferLink {
                    name: offer.into(),
                    digest: digest.into(),
                }),
            },
        )?;
        Ok(digest.into())
    }
}

#[cfg(test)]
mod tests {
    use super::AccessQuestion;
    use crate::manage::OfferedProfile;
    use crate::{FakeHost, HostCall, Kernel, MemState};

    #[test]
    fn adopt_question_says_watane_does_not_name_the_mod() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        let profile = "{}";
        k.host.offered_profiles.push(OfferedProfile {
            name: "p".into(),
            description: "d".into(),
            profile: profile.into(),
        });
        k.manage_adopt(
            "page",
            "p",
            &crate::access::digest(profile.as_bytes()),
            "mine",
        )
        .unwrap();
        let text = k
            .host
            .calls
            .iter()
            .rev()
            .find_map(|call| match call {
                HostCall::AccessAsk {
                    question: AccessQuestion::Store { text, .. },
                    ..
                } => Some(text),
                _ => None,
            })
            .unwrap();
        assert!(
            text.ends_with(
                "New profile\nAdopted from an offer; watane does not say which mod offered it"
            ),
            "{text}"
        );
    }

    #[test]
    fn ac1_collect_bounds_deduplicates_and_pages() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.host.offered_profiles = (0..65)
            .map(|i| OfferedProfile {
                name: format!("p{i}"),
                description: "d".into(),
                profile: r#"{"backend":"claude","tools":[]}"#.into(),
            })
            .collect();
        k.host
            .offered_profiles
            .push(k.host.offered_profiles[0].clone());
        assert_eq!(k.manage_offers("page", 0, 0).unwrap_err().code(), "refused");
        assert_eq!(k.manage_offers("page", 0, 99).unwrap().len(), 16);
        assert_eq!(k.manage_offers("page", 0, 16).unwrap().len(), 16);
        let first = k.manage_offers("page", 0, 1).unwrap().remove(0);
        assert_eq!(first.name, "p0");
        assert_eq!(
            k.manage_offer_text("page", "p0", "bad").unwrap_err().code(),
            "refused"
        );
        assert_eq!(
            k.manage_adopt("page", "p0", "bad", "made")
                .unwrap_err()
                .code(),
            "refused"
        );
        assert_eq!(
            first.bytes as usize,
            k.manage_offer_text("page", "p0", &first.digest)
                .unwrap()
                .len()
        );
        assert_eq!(k.manage_offers("page", 48, 16).unwrap().len(), 16);
        assert!(k.manage_offers("page", 64, 16).unwrap().is_empty());
    }

    #[test]
    fn ac2_adopt_answer_links_and_change_stales_until_readoption() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        let text = r#"{"backend":"claude","tools":[]}"#;
        k.host.offered_profiles.push(OfferedProfile {
            name: "p".into(),
            description: "d".into(),
            profile: text.into(),
        });
        let digest = k.manage_offers("page", 0, 1).unwrap()[0].digest.clone();
        k.manage_adopt("page", "p", &digest, "mine").unwrap();
        assert!(k.manage_profiles("page", None, 10).unwrap().is_empty());
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        assert_eq!(k.manage_profile("page", "mine").unwrap(), text);
        k.host.offered_profiles[0].profile =
            r#"{"backend":"claude","tools":[],"max-turns":2}"#.into();
        k.manage_offers("page", 0, 1).unwrap();
        assert!(k.manage_profiles("page", None, 10).unwrap()[0].stale);
        assert_eq!(
            k.manage_allow("page", "page", "mine").unwrap_err().code(),
            "refused"
        );
        k.host.offered_profiles.clear();
        k.manage_offers("page", 0, 1).unwrap();
        assert!(k.manage_profiles("page", None, 10).unwrap()[0].stale);
        assert!(crate::access::index(&mut k.state)[0].gone);
        k.host.offered_profiles.push(OfferedProfile {
            name: "p".into(),
            description: "d".into(),
            profile: text.into(),
        });
        k.manage_offers("page", 0, 1).unwrap();
        assert!(!crate::access::index(&mut k.state)[0].gone);
        k.manage_adopt("page", "p", &digest, "mine").unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        let row = &k.manage_profiles("page", None, 10).unwrap()[0];
        assert!(!row.stale);
        assert_eq!(row.rev, 2);
    }
    #[test]
    fn val_collect_filters_invalid_names_and_long_descriptions_and_deduplicates() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.host.offered_profiles = vec![
            OfferedProfile {
                name: "bad name".into(),
                description: "d".into(),
                profile: "{}".into(),
            },
            OfferedProfile {
                name: "too-long".into(),
                description: "d".repeat(257),
                profile: "{}".into(),
            },
            OfferedProfile {
                name: "too-wide".into(),
                description: "d".into(),
                profile: "x".repeat(65_537),
            },
            OfferedProfile {
                name: "not-text".into(),
                description: "d".into(),
                profile: "bad\u{0000}text".into(),
            },
            OfferedProfile {
                name: "ok".into(),
                description: "d".into(),
                profile: "{}".into(),
            },
            OfferedProfile {
                name: "ok".into(),
                description: "d".into(),
                profile: "{}".into(),
            },
        ];
        let offers = k.manage_offers("page", 0, 16).unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].name, "ok");
        assert_eq!(
            k.manage_adopt("page", "ok", &offers[0].digest, "bad name")
                .unwrap_err()
                .code(),
            "refused"
        );
        k.manage_adopt("page", "ok", &offers[0].digest, "mine")
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        let offers = k.manage_offers("page", 0, 16).unwrap();
        assert_eq!(offers[0].adopted_as, ["mine"]);
        k.host.offered_profiles.clear();
        k.manage_offers("page", 0, 16).unwrap();
        let profile = k.manage_profiles("page", None, 16).unwrap().remove(0);
        assert_eq!(profile.offer.as_deref(), Some("ok"));
        assert!(!profile.stale);
    }
    #[test]
    fn val_adopt_over_a_profile_names_its_changed_fields_only() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.host.offered_profiles.push(OfferedProfile {
            name: "p".into(),
            description: "d".into(),
            profile: r#"{"backend":"claude","tools":[]}"#.into(),
        });
        let digest = k.manage_offers("page", 0, 1).unwrap()[0].digest.clone();
        k.manage_adopt("page", "p", &digest, "mine").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        let last = |k: &Kernel<MemState, FakeHost>| {
            k.host
                .calls
                .iter()
                .rev()
                .find_map(|c| match c {
                    crate::HostCall::AccessAsk {
                        question: crate::manage::AccessQuestion::Store { text, .. },
                        ..
                    } => Some(text.clone()),
                    _ => None,
                })
                .unwrap()
        };
        k.host.offered_profiles[0].profile = r#"{"backend":"claude","tools":["Read"]}"#.into();
        let digest = k.manage_offers("page", 0, 1).unwrap()[0].digest.clone();
        k.manage_adopt("page", "p", &digest, "mine").unwrap();
        assert!(last(&k).contains("\nChanged: tools\n"), "{}", last(&k));
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        k.manage_adopt("page", "p", &digest, "mine").unwrap();
        assert!(!last(&k).contains("Changed:"), "{}", last(&k));
    }
    #[test]
    fn regress_s169_collect_drops_a_valid_offer_over_64_kib() {
        let wide = format!(
            r#"{{"system-prompt":{{"append":"{}"}}}}"#,
            "x".repeat(65_536)
        );
        assert!(crate::manage::valid_profile_text(&wide));
        let kept = super::collect(vec![OfferedProfile {
            name: "wide".into(),
            description: "d".into(),
            profile: wide,
        }]);
        assert!(kept.is_empty());
    }
    #[test]
    fn regress_s169_adopt_as_refuses_made_and_other_offer_profiles() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..Default::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "made", "{}").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        for name in ["a", "b"] {
            k.host.offered_profiles.push(OfferedProfile {
                name: name.into(),
                description: "d".into(),
                profile: "{}".into(),
            });
        }
        let d = crate::access::digest(b"{}");
        k.manage_adopt("page", "a", &d, "froma").unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        for target in ["made", "froma"] {
            match k.manage_adopt("page", "b", &d, target) {
                Err(crate::error::KernelError::Refused(rs)) => {
                    assert_eq!(rs[0].field, "as", "{target}")
                }
                other => panic!("{target}: {other:?}"),
            }
        }
    }
}
