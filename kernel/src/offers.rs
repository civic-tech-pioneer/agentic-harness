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
    use crate::state::State;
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
        assert!(k.manage_profiles("page", None, 10).unwrap()[0].stale); // AGT-F-2 changed offered content is not used until adopted again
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

    fn open_kernel() -> Kernel<MemState, FakeHost> {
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
    fn offer(name: &str, profile: &str) -> OfferedProfile {
        OfferedProfile {
            name: name.into(),
            description: "d".into(),
            profile: profile.into(),
        }
    }
    fn refused(r: Result<impl std::fmt::Debug, crate::error::KernelError>) -> (String, String) {
        match r {
            Err(crate::error::KernelError::Refused(rs)) => {
                (rs[0].field.clone(), rs[0].reason.clone())
            }
            other => panic!("expected a refusal: {other:?}"),
        }
    }
    fn asks(k: &Kernel<MemState, FakeHost>) -> usize {
        k.host
            .calls
            .iter()
            .filter(|c| {
                matches!(
                    c,
                    HostCall::AccessAsk {
                        question: AccessQuestion::Store { .. },
                        ..
                    }
                )
            })
            .count()
    }
    fn last_summary(k: &Kernel<MemState, FakeHost>) -> String {
        k.host
            .calls
            .iter()
            .rev()
            .find_map(|c| match c {
                HostCall::AccessAsk {
                    question: AccessQuestion::Store { text, .. },
                    ..
                } => Some(text.clone()),
                _ => None,
            })
            .unwrap()
    }

    // Mutants: the 65_536 bound `>` to `>=` (an offer of exactly 64 KiB is dropped); the bound
    // deleted or raised (regress_s169 above kills those); the description bound `>` to `>=`
    // (a 256-byte description is dropped).
    #[test]
    fn s179_ac1_collect_keeps_the_offers_at_their_bounds() {
        let pad = |total: usize| {
            let wrap = r#"{"system-prompt":{"append":""}}"#.len();
            format!(
                r#"{{"system-prompt":{{"append":"{}"}}}}"#,
                "x".repeat(total - wrap)
            )
        };
        let exact = pad(65_536);
        assert_eq!(exact.len(), 65_536);
        assert!(crate::manage::valid_profile_text(&exact));
        let mut at_limit = offer("exact", &exact);
        at_limit.description = "d".repeat(256);
        let kept = super::collect(vec![at_limit, offer("over", &pad(65_537))]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].0.name, "exact");
    }

    // Mutants: the `valid_profile_text` guard deleted in `collect` (a short invalid text with a
    // clean name is kept); the name guard deleted (`bad name` kept); the description guard
    // deleted (257 bytes kept).
    #[test]
    fn s179_ac1_collect_drops_each_kind_of_bad_offer_alone() {
        let ok = r#"{"backend":"claude","tools":[]}"#;
        let mut long = offer("long", ok);
        long.description = "d".repeat(257);
        let kept = super::collect(vec![
            offer("not-json", "not json at all"),
            offer("bad name", ok),
            offer("", ok),
            offer(&"n".repeat(65), ok),
            long,
            offer("fine.name_1-x", ok),
            offer(&"m".repeat(64), ok),
        ]);
        let names: Vec<&str> = kept.iter().map(|(o, _)| o.name.as_str()).collect();
        assert_eq!(names, ["fine.name_1-x", &"m".repeat(64)]);
    }

    // Mutants: `kept.len() == 64` to `== 65` or deleted (65 kept); the dedup key reduced to the
    // name (a same-name other-digest offer dropped) or to the digest (a same-digest other-name
    // offer dropped).
    #[test]
    fn s179_ac1_collect_keeps_64_and_dedups_by_name_and_digest() {
        let a = r#"{"backend":"claude","tools":[]}"#;
        let b = r#"{"backend":"claude","tools":["Read"]}"#;
        let kept = super::collect(vec![
            offer("one", a),
            offer("one", a),
            offer("one", b),
            offer("two", a),
        ]);
        assert_eq!(kept.len(), 3);
        let many: Vec<_> = (0..70).map(|i| offer(&format!("p{i}"), a)).collect();
        let kept = super::collect(many);
        assert_eq!(kept.len(), 64);
        assert_eq!(kept[63].0.name, "p63");
    }

    // Mutants: `max.min(16)` to `max` (a page of 99 returns all) or `.min(17)`; the `max == 0`
    // guard deleted (an empty page) or its field changed.
    #[test]
    fn s179_ac1_offers_page_clips_at_16_and_max_zero_names_max() {
        let mut k = open_kernel();
        k.host.offered_profiles = (0..30)
            .map(|i| offer(&format!("p{i}"), r#"{"backend":"claude"}"#))
            .collect();
        assert_eq!(k.manage_offers("page", 0, 17).unwrap().len(), 16);
        assert_eq!(k.manage_offers("page", 0, 1000).unwrap().len(), 16);
        assert_eq!(k.manage_offers("page", 0, 15).unwrap().len(), 15);
        assert_eq!(k.manage_offers("page", 25, 16).unwrap().len(), 5);
        assert_eq!(
            refused(k.manage_offers("page", 0, 0)),
            ("max".into(), "must be positive".into())
        );
    }

    // Mutants: the name test deleted or inverted in `adopted_as`; the digest test deleted (a
    // changed offer lists the old adoption).
    #[test]
    fn s179_ac2_adopted_as_matches_by_name_and_digest() {
        let mut k = open_kernel();
        let a = r#"{"backend":"claude","tools":[]}"#;
        let b = r#"{"backend":"claude","tools":["Read"]}"#;
        k.host.offered_profiles = vec![offer("p", a), offer("q", a)];
        let offers = k.manage_offers("page", 0, 16).unwrap();
        assert!(offers.iter().all(|o| o.adopted_as.is_empty()));
        k.manage_adopt("page", "p", &offers[0].digest, "mine")
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        let offers = k.manage_offers("page", 0, 16).unwrap();
        assert_eq!(offers[0].adopted_as, ["mine"]);
        assert!(offers[1].adopted_as.is_empty(), "same digest, other name");
        k.host.offered_profiles = vec![offer("p", b), offer("p", a)];
        let offers = k.manage_offers("page", 0, 16).unwrap();
        assert!(offers[0].adopted_as.is_empty(), "same name, other digest");
        assert_eq!(offers[1].adopted_as, ["mine"]);
    }

    // Mutants: the digest test deleted in `manage_offer_text` or in `manage_adopt` (a wrong digest
    // is served or adopted); the name test deleted; the reason or field changed.
    #[test]
    fn s179_ac2_wrong_digest_or_name_is_no_longer_offered() {
        let mut k = open_kernel();
        let a = r#"{"backend":"claude","tools":[]}"#;
        k.host.offered_profiles = vec![offer("p", a), offer("q", "{}")];
        let good = k.manage_offers("page", 0, 16).unwrap()[0].digest.clone();
        let other = crate::access::digest(b"{}");
        let gone = ("offer".to_string(), "no longer offered".to_string());
        assert_eq!(refused(k.manage_offer_text("page", "p", &other)), gone);
        assert_eq!(refused(k.manage_offer_text("page", "none", &good)), gone);
        assert_eq!(refused(k.manage_adopt("page", "p", &other, "mine")), gone);
        assert_eq!(refused(k.manage_adopt("page", "none", &good, "mine")), gone);
        assert_eq!(asks(&k), 0);
        assert_eq!(k.manage_offer_text("page", "p", &good).unwrap(), a);
    }

    // Mutants: the `valid_name(as_name)` guard deleted (an `as` of "a b" reaches a question) or
    // its field or reason changed; the 64-byte bound lowered.
    #[test]
    fn s179_ac3_adopt_as_outside_the_grammar_names_as() {
        let mut k = open_kernel();
        k.host.offered_profiles = vec![offer("p", "{}")];
        let d = crate::access::digest(b"{}");
        for bad in ["a b", "", &"x".repeat(65), "a/b"] {
            assert_eq!(
                refused(k.manage_adopt("page", "p", &d, bad)),
                ("as".into(), "invalid profile name".into()),
                "{bad:?}"
            );
        }
        assert_eq!(asks(&k), 0);
        k.manage_adopt("page", "p", &d, &"x".repeat(64)).unwrap();
        assert_eq!(asks(&k), 1);
    }

    // Mutants: `is_none_or` to `is_some_and` (a made profile is overwritten); `link.name != offer`
    // to `==` or deleted (another offer's adoption is overwritten); the reason changed.
    #[test]
    fn s179_ac3_adopt_onto_a_made_or_other_offers_profile_is_refused() {
        let mut k = open_kernel();
        k.manage_put_profile("page", "made", "{}").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.host.offered_profiles = vec![offer("a", "{}"), offer("b", "{}")];
        let d = crate::access::digest(b"{}");
        k.manage_adopt("page", "a", &d, "froma").unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        let before = asks(&k);
        for target in ["made", "froma"] {
            assert_eq!(
                refused(k.manage_adopt("page", "b", &d, target)),
                ("as".into(), "profile belongs to another offer".into()),
                "{target}"
            );
        }
        assert_eq!(asks(&k), before, "no question was asked");
        k.manage_on_ended("t3");
        k.manage_adopt("page", "a", &d, "froma").unwrap();
        assert_eq!(asks(&k), before + 1, "the same offer may adopt again");
    }

    // Mutants (#162): `index.len() >= 256` to `> 256` (a 257th row is asked for) or the guard
    // deleted; `old.is_none()` deleted (an existing name at 256 rows is refused).
    #[test]
    fn s179_ac3_a_new_name_at_256_profiles_is_refused() {
        let mut k = open_kernel();
        let d = crate::access::digest(b"{}");
        let row = |n: usize| crate::access::ProfileIndexEntry {
            name: format!("r{n}"),
            digest: d.clone(),
            rev: 1,
            bytes: 2,
            offer: None,
            stale: false,
            gone: false,
        };
        let link = crate::access::OfferLink {
            name: "p".into(),
            digest: d.clone(),
        };
        let mut rows: Vec<_> = (0..255).map(row).collect();
        rows[0].offer = Some(link);
        crate::manage::put(&mut k.state, "profiles", &rows);
        k.state.put("profile/r0", b"{}".to_vec()).unwrap();
        k.host.offered_profiles = vec![offer("p", "{}")];
        k.manage_adopt("page", "p", &d, "new255").unwrap();
        assert_eq!(asks(&k), 1, "the 256th profile is allowed");
        rows.push(row(255));
        crate::manage::put(&mut k.state, "profiles", &rows);
        assert_eq!(
            refused(k.manage_adopt("page", "p", &d, "new256")),
            ("as".into(), "256 profiles".into())
        );
        assert_eq!(asks(&k), 1, "no question for the 257th");
        k.manage_adopt("page", "p", &d, "r0").unwrap();
        assert_eq!(
            asks(&k),
            2,
            "an existing name at 256 rows may be adopted over"
        );
    }

    // Mutants (#162): `summary.len() > 4096` to `>= 4096`, `> 4097` or deleted (a wide summary
    // reaches the participant, or one of exactly 4096 is refused); the reason or field changed.
    #[test]
    fn s179_ac3_a_summary_over_4_kib_is_refused_without_a_question() {
        let mut k = open_kernel();
        // `n` full rules plus a last one of `w` filler bytes, to land the summary on 4096.
        let profile_with = |n: usize, w: usize| {
            let mut rules: Vec<String> = (0..n).map(|i| format!("Read(/{i:0>60})")).collect();
            if w > 0 {
                rules.push(format!("Read(/z{})", "0".repeat(w)));
            }
            serde_json::json!({"backend":"claude","tools":["Read"],"allow":rules}).to_string()
        };
        let summary_len = |n: usize, w: usize| {
            crate::manage::reach(&profile_with(n, w), None)
                .unwrap()
                .len()
                + "\nNew profile".len()
                + "\nAdopted from an offer; watane does not say which mod offered it".len()
        };
        let mut n = 1;
        while summary_len(n + 1, 0) <= 4096 {
            n += 1;
        }
        n -= 1;
        let mut w = 1;
        while summary_len(n, w) < 4096 {
            w += 1;
        }
        assert_eq!(summary_len(n, w), 4096);
        let fits = profile_with(n, w);
        let wide = profile_with(n, w + 1);
        assert!(crate::manage::valid_profile_text(&wide), "{}", wide.len());
        k.host.offered_profiles = vec![offer("fits", &fits), offer("wide", &wide)];
        let (df, dw) = (
            crate::access::digest(fits.as_bytes()),
            crate::access::digest(wide.as_bytes()),
        );
        k.manage_adopt("page", "fits", &df, "fits").unwrap();
        assert_eq!(last_summary(&k).len(), 4096);
        let before = asks(&k);
        assert_eq!(
            refused(k.manage_adopt("page", "wide", &dw, "wide")),
            ("profile".into(), "too wide to show".into())
        );
        assert_eq!(asks(&k), before);
    }

    // Mutants (#162 r1 F1.1, offers.rs:151): `!fields.is_empty()` to `true` (an unchanged
    // re-adoption says "Changed:"); `old.is_some()` to `true` or `false` (a new profile lacks
    // "New profile", or a re-adoption says it).
    #[test]
    fn s179_ac3_unchanged_readoption_has_no_changed_line_and_a_new_one_says_new() {
        let mut k = open_kernel();
        let text = r#"{"backend":"claude","tools":[]}"#;
        k.host.offered_profiles = vec![offer("p", text)];
        let d = crate::access::digest(text.as_bytes());
        k.manage_adopt("page", "p", &d, "mine").unwrap();
        let first = last_summary(&k);
        assert!(first.contains("\nNew profile\n"), "{first}");
        assert!(!first.contains("Changed:"), "{first}");
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.manage_adopt("page", "p", &d, "mine").unwrap();
        let again = last_summary(&k);
        assert!(!again.contains("Changed:"), "{again}");
        assert!(!again.contains("New profile"), "{again}");
    }

    // Mutants: `named && !same` to `!same` (a returned-gone row turns stale) or `row.stale ||`
    // deleted (a stale row clears); `gone = !named` inverted; `changed` never set (the marks
    // are not stored); a made profile touched.
    #[test]
    fn s179_ac4_gone_follows_the_name_and_stale_follows_the_digest() {
        let mut k = open_kernel();
        let a = r#"{"backend":"claude","tools":[]}"#;
        let b = r#"{"backend":"claude","tools":["Read"]}"#;
        k.host.offered_profiles = vec![offer("p", a)];
        let d = crate::access::digest(a.as_bytes());
        k.manage_adopt("page", "p", &d, "mine").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        let flags = |k: &mut Kernel<MemState, FakeHost>| {
            let row = crate::access::index(&mut k.state).remove(0);
            (row.stale, row.gone)
        };
        k.manage_offers("page", 0, 1).unwrap();
        assert_eq!(flags(&mut k), (false, false));
        k.host.offered_profiles.clear();
        k.manage_offers("page", 0, 1).unwrap();
        assert_eq!(flags(&mut k), (false, true), "gone, not stale");
        k.host.offered_profiles = vec![offer("p", a)];
        k.manage_offers("page", 0, 1).unwrap();
        assert_eq!(flags(&mut k), (false, false), "gone clears");
        k.host.offered_profiles = vec![offer("p", b)];
        k.manage_offers("page", 0, 1).unwrap();
        assert_eq!(flags(&mut k), (true, false), "another digest is stale");
        k.host.offered_profiles.clear();
        k.manage_offers("page", 0, 1).unwrap();
        assert_eq!(flags(&mut k), (true, true), "stale kept after gone");
        k.host.offered_profiles = vec![offer("p", a)];
        k.manage_offers("page", 0, 1).unwrap();
        assert_eq!(flags(&mut k), (true, false), "stale kept when unchanged");
        k.manage_put_profile("page", "made", "{}").unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.host.offered_profiles.clear();
        k.manage_offers("page", 0, 1).unwrap();
        let rows = crate::access::index(&mut k.state);
        let made = rows.iter().find(|r| r.name == "made").unwrap();
        assert!(!made.gone && !made.stale);
    }
}
