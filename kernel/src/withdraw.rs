//! Profile withdrawal and its kernel timer (TECHNICAL 9.10).

use crate::access;
use crate::error::KernelError;
use crate::manage::{put, read, refusal, Pending};
use crate::quota::{segment, Usage};
use crate::record::Record;
use crate::sessions::{Host, Kernel};
use crate::state::State;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
struct Withdrawal {
    client: String,
    profiles: Vec<ProfileCutoff>,
}
#[derive(Clone, Serialize, Deserialize)]
struct ProfileCutoff {
    name: String,
    below: u64,
}
fn load_withdrawing(state: &mut impl State) -> Result<Vec<Withdrawal>, ()> {
    match state.get("withdrawing") {
        None => Ok(Vec::new()),
        Some(raw) => serde_json::from_slice(&raw).map_err(|_| ()),
    }
}

fn number(id: &str) -> Option<u64> {
    id.strip_prefix('s')?.parse().ok()
}
fn cutoff(state: &mut impl State) -> u64 {
    state
        .get("next-id")
        .and_then(|v| std::str::from_utf8(&v).ok()?.parse().ok())
        .unwrap_or(u64::MAX)
}

pub(crate) fn withdrawing_clients(state: &mut impl State, profile: &str) -> Option<Vec<String>> {
    load_withdrawing(state).ok().map(|rows| {
        rows.into_iter()
            .filter(|row| row.profiles.iter().any(|p| p.name == profile))
            .map(|row| row.client)
            .collect()
    })
}
pub(crate) fn has_client_withdrawing(state: &mut impl State, client: &str) -> bool {
    load_withdrawing(state).map_or(true, |rows| {
        rows.iter()
            .any(|r| r.client == client && !r.profiles.is_empty())
    })
}

impl<S: State, H: Host> Kernel<S, H> {
    pub(crate) fn withdrawing(&mut self, owner: &str, rec: &Record) -> bool {
        let root = match &rec.parent {
            Some(id) => match Record::load(&mut self.state, id) {
                Some(root) => root,
                None => return true,
            },
            None => rec.clone(),
        };
        let Some(n) = number(&root.id) else {
            return true;
        };
        load_withdrawing(&mut self.state).map_or(true, |rows| {
            rows.iter().any(|w| {
                w.client == owner
                    && w.profiles
                        .iter()
                        .any(|p| p.name == root.profile && n < p.below)
            })
        })
    }

    pub fn manage_withdraw(
        &mut self,
        caller: &str,
        client: &str,
        profile: &str,
    ) -> Result<u32, KernelError> {
        self.lease(caller)?;
        let mut clients: Vec<String> = read(&mut self.state, "clients").unwrap_or_default();
        clients.push("page".into());
        if !clients.iter().any(|c| c == client) {
            return Err(refusal("client", "not a client of the kernel"));
        }
        if !access::index(&mut self.state)
            .iter()
            .any(|p| p.name == profile)
        {
            return Err(refusal("profile", "no such profile"));
        }
        let mut rows = load_withdrawing(&mut self.state)
            .map_err(|_| refusal("profile", "unreadable withdrawal state"))?;
        let below = cutoff(&mut self.state);
        let mut entries = access::entries(&mut self.state, client).unwrap_or_default();
        entries.retain(|e| e.profile != profile);
        put(&mut self.state, &format!("access/{client}"), &entries);
        self.state
            .delete(&format!("access-fields/{client}/{profile}"));
        let asks: Vec<String> = read(&mut self.state, "access-asks").unwrap_or_default();
        for id in asks {
            if matches!(read::<Pending>(&mut self.state, &format!("access-ask/{id}")),
                Some(Pending::Allow { client: c, profile: p, .. }) if c == client && p == profile)
            {
                self.cancel_question(&id);
            }
        }
        if let Some(row) = rows.iter_mut().find(|r| r.client == client) {
            if let Some(p) = row.profiles.iter_mut().find(|p| p.name == profile) {
                p.below = below;
            } else {
                row.profiles.push(ProfileCutoff {
                    name: profile.into(),
                    below,
                });
            }
        } else {
            rows.push(Withdrawal {
                client: client.into(),
                profiles: vec![ProfileCutoff {
                    name: profile.into(),
                    below,
                }],
            });
        }
        put(&mut self.state, "withdrawing", &rows);
        let left = self.withdraw_batch(client, profile, below);
        self.withdraw_cleanup(client, profile, left);
        self.after_call();
        Ok(left)
    }

    fn withdraw_ids(&mut self, client: &str, profile: &str, below: u64) -> Vec<Record> {
        let usage = Usage::load(&mut self.state, &Usage::owner_key(client));
        let mut records = Vec::new();
        for n in 0..usage.pages.len() {
            let key = format!("owner/{}/{n}", segment(client));
            let ids: Vec<String> = read(&mut self.state, &key).unwrap_or_default();
            for id in ids {
                if let Some(rec) = Record::load(&mut self.state, &id) {
                    let root = match &rec.parent {
                        Some(parent) => Record::load(&mut self.state, parent),
                        None => Some(rec.clone()),
                    };
                    if root.as_ref().is_some_and(|r| {
                        r.profile == profile && number(&r.id).is_some_and(|v| v < below)
                    }) && rec.turn.is_active()
                    {
                        records.push(rec);
                    }
                }
            }
        }
        records.sort_by_key(|r| number(&r.id).unwrap_or(u64::MAX));
        records
    }

    fn withdraw_batch(&mut self, client: &str, profile: &str, below: u64) -> u32 {
        let records = self.withdraw_ids(client, profile, below);
        let mut ended = 0;
        for rec in &records {
            if Record::load(&mut self.state, &rec.id).is_none_or(|r| !r.turn.is_active()) {
                continue;
            }
            let children: Vec<String> = if rec.parent.is_none() {
                rec.children
                    .iter()
                    .filter(|id| {
                        Record::load(&mut self.state, id).is_some_and(|c| c.turn.is_active())
                    })
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };
            let cascade = 1 + children.len();
            if ended > 0 && ended + cascade > 16 {
                break;
            }
            if self.cancel_session(client, &rec.id).is_ok() {
                ended += 1;
                for child in children {
                    if Record::load(&mut self.state, &child).is_some_and(|c| c.turn.is_active()) {
                        if self.cancel_session(client, &child).is_ok() {
                            ended += 1;
                        }
                    } else {
                        ended += 1;
                    }
                }
            }
        }
        self.withdraw_ids(client, profile, below).len() as u32
    }

    fn withdraw_cleanup(&mut self, client: &str, profile: &str, left: u32) {
        let mut rows: Vec<Withdrawal> = read(&mut self.state, "withdrawing").unwrap_or_default();
        if left == 0 {
            for row in &mut rows {
                if row.client == client {
                    row.profiles.retain(|p| p.name != profile);
                }
            }
            rows.retain(|r| !r.profiles.is_empty());
        }
        put(&mut self.state, "withdrawing", &rows);
        if !rows.is_empty() {
            self.host.timer_after("withdraw", 0);
        }
    }

    pub(crate) fn withdraw_firing(&mut self) {
        let rows: Vec<Withdrawal> = read(&mut self.state, "withdrawing").unwrap_or_default();
        if let Some((client, p)) = rows
            .first()
            .and_then(|r| r.profiles.first().map(|p| (r.client.clone(), p.clone())))
        {
            let left = self.withdraw_batch(&client, &p.name, p.below);
            self.withdraw_cleanup(&client, &p.name, left);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::{AccessEntry, ProfileIndexEntry};
    use crate::record::Turn;
    use crate::sessions::{FakeHost, HostCall};
    use crate::state::MemState;

    fn setup() -> Kernel<MemState, FakeHost> {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        put(&mut k.state, "clients", &vec!["local/c"]);
        let digest = access::digest(b"{}");
        k.state.put("profile/p", b"{}".to_vec()).unwrap();
        put(
            &mut k.state,
            "profiles",
            &vec![ProfileIndexEntry {
                name: "p".into(),
                digest: digest.clone(),
                rev: 1,
                bytes: 2,
                offer: None,
                stale: false,
                gone: false,
            }],
        );
        put(
            &mut k.state,
            "access/local/c",
            &vec![AccessEntry {
                profile: "p".into(),
                digest,
                rev: 1,
                skills: vec![],
            }],
        );
        k.state
            .put("access-fields/local/c/p", b"{}".to_vec())
            .unwrap();
        k
    }

    fn add(k: &mut Kernel<MemState, FakeHost>, n: u64, profile: &str) {
        let digest = access::digest(b"{}");
        let rec = Record {
            id: format!("s{n}"),
            owner: "local/c".into(),
            profile: profile.into(),
            profile_digest: Some(digest),
            turn: Turn::Running {
                since: 0,
                activity: None,
            },
            ..Record::default()
        };
        rec.save(&mut k.state).unwrap();
        let mut ids: Vec<String> = read(&mut k.state, "owner/local%2Fc/0").unwrap_or_default();
        ids.push(rec.id);
        put(&mut k.state, "owner/local%2Fc/0", &ids);
        let mut usage = Usage::load(&mut k.state, &Usage::owner_key("local/c"));
        usage.pages = vec![ids.len() as u32];
        usage
            .save(&mut k.state, &Usage::owner_key("local/c"))
            .unwrap();
    }

    #[test]
    fn ac1_withdraw_removes_grant_fields_and_question() {
        let mut k = setup();
        k.state.put("next-id", b"2".to_vec()).unwrap();
        add(&mut k, 1, "p");
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 0);
        assert!(access::entries(&mut k.state, "local/c").unwrap().is_empty());
        assert!(k.state.get("access-fields/local/c/p").is_none());
    }

    #[test]
    fn ac2_batches_and_cutoff_guard_old_work() {
        let mut k = setup();
        for n in 1..=20 {
            add(&mut k, n, "p");
        }
        k.state.put("next-id", b"21".to_vec()).unwrap();
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 4);
        assert!(withdrawing_clients(&mut k.state, "p")
            .unwrap()
            .contains(&"local/c".to_string()));
        let old = Record::load(&mut k.state, "s20").unwrap();
        assert!(k.withdrawing("local/c", &old));
        k.manage_allow("page", "local/c", "p").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        assert!(
            !k.may_work("local/c", &old),
            "re-allow cannot resume old work during the timer batch"
        );
        let reason = match k.work_access_error("local/c", &old) {
            KernelError::Refused(reasons) => reasons[0].reason.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(reason, "this client may not use this profile");
        let mut child = old.clone();
        child.id = "s21".into();
        child.parent = Some("s20".into());
        let reason = match k.work_access_error("local/c", &child) {
            KernelError::Refused(reasons) => reasons[0].reason.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(reason, "this client may not use this profile");
        k.withdraw_firing();
        assert!(!withdrawing_clients(&mut k.state, "p")
            .unwrap()
            .contains(&"local/c".to_string()));
        assert!(!Record::load(&mut k.state, "s20").unwrap().turn.is_active());
    }
    #[test]
    fn ac2_a_batch_ends_a_whole_root_cascade() {
        let mut k = setup();
        for n in 1..=20 {
            add(&mut k, n, "p");
        }
        let mut root = Record::load(&mut k.state, "s1").unwrap();
        root.children = vec!["s2".into(), "s3".into(), "s4".into()];
        root.save(&mut k.state).unwrap();
        for n in 2..=4 {
            let mut child = Record::load(&mut k.state, &format!("s{n}")).unwrap();
            child.parent = Some("s1".into());
            child.save(&mut k.state).unwrap();
        }
        k.state.put("next-id", b"21".to_vec()).unwrap();
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 4);
        for n in 1..=4 {
            assert!(!Record::load(&mut k.state, &format!("s{n}"))
                .unwrap()
                .turn
                .is_active()); // AGT-F-57 running turns end, child sessions included
        }
    }
    #[test]
    fn ac2_unreadable_withdrawal_state_fails_closed() {
        let mut k = setup();
        k.state.put("withdrawing", b"broken".to_vec()).unwrap();
        assert!(withdrawing_clients(&mut k.state, "p").is_none());
        assert_eq!(
            k.manage_withdraw("page", "local/c", "p")
                .unwrap_err()
                .code(),
            "refused"
        );
    }
    #[test]
    fn ac1_real_pinned_session_loses_new_input_on_withdrawal() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                generation: 1,
                connection_id: Some("c1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", "{}").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        put(&mut k.state, "clients", &vec!["local/c"]);
        k.manage_allow("page", "local/c", "p").unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        let id = k.start("local/c", "start", "p", "{}", "hi").unwrap().value;
        k.state.put("next-id", b"2".to_vec()).unwrap();
        k.manage_withdraw("page", "local/c", "p").unwrap();
        assert_eq!(
            k.say("local/c", &id, "later", "hi").unwrap_err().code(),
            "refused" // AGT-F-57 a withdrawn permission refuses new work
        );
    }

    #[test]
    fn ac3_timer_finishes_without_page_requests() {
        let mut k = setup();
        for n in 1..=17 {
            add(&mut k, n, "p");
        }
        k.state.put("next-id", b"18".to_vec()).unwrap();
        k.manage_withdraw("page", "local/c", "p").unwrap();
        k.host.calls.clear();
        k.timer("withdraw");
        assert!(!withdrawing_clients(&mut k.state, "p")
            .unwrap()
            .contains(&"local/c".to_string()));
        assert!(!k
            .host
            .calls
            .iter()
            .any(|c| matches!(c, HostCall::AccessAsk { .. })));
    }

    #[test]
    fn val_withdraw_cancels_pending_allow_and_rearms_latest_cutoff() {
        let mut k = setup();
        add(&mut k, 1, "p");
        k.state.put("next-id", b"2".to_vec()).unwrap();
        put(&mut k.state, "access/local/c", &Vec::<AccessEntry>::new());
        k.manage_allow("page", "local/c", "p").unwrap();
        let ask = k
            .host
            .calls
            .iter()
            .rev()
            .find_map(|c| match c {
                HostCall::AccessAsk { stream, .. } => Some(stream.clone()),
                _ => None,
            })
            .unwrap();
        assert!(
            k.state.get(&format!("access-ask/{ask}")).is_some(),
            "ask {ask} was not pending"
        );
        k.manage_withdraw("page", "local/c", "p").unwrap();
        assert!(k.state.get(&format!("access-ask/{ask}")).is_none());
        assert!(
            k.host
                .calls
                .iter()
                .any(|c| matches!(c, HostCall::CancelStream { stream } if stream == &ask)),
            "calls: {:?}",
            k.host.calls
        );

        add(&mut k, 2, "p");
        k.state.put("next-id", b"3".to_vec()).unwrap();
        k.manage_withdraw("page", "local/c", "p").unwrap();
        let rows: Vec<Withdrawal> = read(&mut k.state, "withdrawing").unwrap_or_default();
        assert!(rows.is_empty() || rows[0].profiles[0].below == 3);
    }

    #[test]
    fn val_withdraw_cutoff_profile_and_client_are_exact() {
        let mut k = setup();
        add(&mut k, 1, "p");
        add(&mut k, 2, "other");
        add(&mut k, 3, "p");
        k.state.put("next-id", b"3".to_vec()).unwrap();
        put(
            &mut k.state,
            "withdrawing",
            &vec![Withdrawal {
                client: "local/c".into(),
                profiles: vec![ProfileCutoff {
                    name: "p".into(),
                    below: 3,
                }],
            }],
        );
        let (one, two, three) = (
            Record::load(&mut k.state, "s1").unwrap(),
            Record::load(&mut k.state, "s2").unwrap(),
            Record::load(&mut k.state, "s3").unwrap(),
        );
        assert!(k.withdrawing("local/c", &one));
        assert!(!k.withdrawing("local/c", &two));
        assert!(!k.withdrawing("local/c", &three));
        assert!(!k.withdrawing("local/other", &one));
    }

    #[test]
    fn val_withdraw_missing_root_fails_closed_for_child() {
        let mut k = setup();
        add(&mut k, 2, "p");
        let mut child = Record::load(&mut k.state, "s2").unwrap();
        child.parent = Some("missing".into());
        assert!(k.withdrawing("local/c", &child));
        let reason = match k.work_access_error("local/c", &child) {
            KernelError::Refused(reasons) => reasons[0].reason.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(reason, "this client may not use this profile");
    }
    fn running(k: &mut Kernel<MemState, FakeHost>, id: &str) -> bool {
        Record::load(&mut k.state, id).unwrap().turn.is_active()
    }
    #[test]
    fn regress_s169_withdraw_ends_only_old_sessions_of_the_profile() {
        let mut k = setup();
        add(&mut k, 1, "p");
        add(&mut k, 2, "other");
        add(&mut k, 3, "p");
        k.state.put("next-id", b"3".to_vec()).unwrap();
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 0);
        assert!(!running(&mut k, "s1"));
        assert!(running(&mut k, "s2"), "another profile's session ended");
        assert!(running(&mut k, "s3"), "a session at the cutoff ended");
    }
    #[test]
    fn regress_s169_withdraw_refuses_an_unknown_client() {
        let mut k = setup();
        match k.manage_withdraw("page", "local/nobody", "p") {
            Err(KernelError::Refused(rs)) => assert_eq!(rs[0].field, "client"),
            other => panic!("{other:?}"),
        }
        assert!(k.state.get("withdrawing").is_none());
    }
    #[test]
    fn regress_s169_withdraw_first_cascade_of_21_is_kept_whole() {
        let mut k = setup();
        for n in 1..=21 {
            add(&mut k, n, "p");
        }
        let mut root = Record::load(&mut k.state, "s1").unwrap();
        root.children = (2..=21).map(|n| format!("s{n}")).collect();
        root.save(&mut k.state).unwrap();
        for n in 2..=21 {
            let mut child = Record::load(&mut k.state, &format!("s{n}")).unwrap();
            child.parent = Some("s1".into());
            child.save(&mut k.state).unwrap();
        }
        k.state.put("next-id", b"22".to_vec()).unwrap();
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 0);
        for n in 1..=21 {
            assert!(!running(&mut k, &format!("s{n}")), "s{n}");
        }
    }
    #[test]
    fn regress_s169_withdraw_rearms_and_raises_the_cutoff() {
        let mut k = setup();
        for n in 1..=17 {
            add(&mut k, n, "p");
        }
        k.state.put("next-id", b"18".to_vec()).unwrap();
        k.host.calls.clear();
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 1);
        assert!(k
            .host
            .calls
            .iter()
            .any(|c| matches!(c, HostCall::TimerAfter { id, delay_ms: 0 } if id == "withdraw")));
        for n in 18..=34 {
            add(&mut k, n, "p");
        }
        k.state.put("next-id", b"35".to_vec()).unwrap();
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 2);
        let rows: Vec<Withdrawal> = read(&mut k.state, "withdrawing").unwrap();
        assert_eq!(rows[0].profiles[0].below, 35);
    }
    #[test]
    fn regress_s169_withdraw_cleanup_keeps_other_clients_rows() {
        let mut k = setup();
        put(&mut k.state, "clients", &vec!["local/c", "local/d"]);
        put(
            &mut k.state,
            "withdrawing",
            &vec![Withdrawal {
                client: "local/d".into(),
                profiles: vec![ProfileCutoff {
                    name: "p".into(),
                    below: 9,
                }],
            }],
        );
        k.state.put("next-id", b"1".to_vec()).unwrap();
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 0);
        assert_eq!(
            withdrawing_clients(&mut k.state, "p").unwrap(),
            vec!["local/d".to_string()]
        );
    }

    fn cutoff_row(client: &str, profile: &str, below: u64) -> Withdrawal {
        Withdrawal {
            client: client.into(),
            profiles: vec![ProfileCutoff {
                name: profile.into(),
                below,
            }],
        }
    }
    fn reason_of(e: KernelError) -> (String, String) {
        match e {
            KernelError::Refused(rs) => (rs[0].field.clone(), rs[0].reason.clone()),
            other => panic!("{other:?}"),
        }
    }

    // Mutants: `withdrawing_clients` filter `p.name == profile` to `!=` or deleted (a client
    // withdrawing another profile is listed); `load_withdrawing(..).ok()` turned to Some(vec![]).
    #[test]
    fn s179_ac5_withdrawing_clients_lists_only_the_asked_profile() {
        let mut k = setup();
        put(
            &mut k.state,
            "withdrawing",
            &vec![
                cutoff_row("local/c", "p", 5),
                cutoff_row("local/d", "other", 5),
            ],
        );
        assert_eq!(
            withdrawing_clients(&mut k.state, "p").unwrap(),
            vec!["local/c".to_string()]
        );
        assert_eq!(
            withdrawing_clients(&mut k.state, "other").unwrap(),
            vec!["local/d".to_string()]
        );
        assert!(withdrawing_clients(&mut k.state, "none")
            .unwrap()
            .is_empty());
    }

    // Mutants: `has_client_withdrawing` `r.client == client` to `!=`, `&&` to `||`, the
    // emptiness test dropped; unreadable state not failing closed (`map_or(true` to `false`).
    #[test]
    fn s179_ac5_has_client_withdrawing_is_per_client_and_fails_closed() {
        let mut k = setup();
        assert!(!has_client_withdrawing(&mut k.state, "local/c"));
        put(
            &mut k.state,
            "withdrawing",
            &vec![
                cutoff_row("local/c", "p", 5),
                Withdrawal {
                    client: "local/e".into(),
                    profiles: vec![],
                },
            ],
        );
        assert!(has_client_withdrawing(&mut k.state, "local/c"));
        assert!(!has_client_withdrawing(&mut k.state, "local/d"));
        assert!(!has_client_withdrawing(&mut k.state, "local/e"));
        k.state.put("withdrawing", b"broken".to_vec()).unwrap();
        assert!(has_client_withdrawing(&mut k.state, "local/d"));
    }

    // Mutants: the `n < p.below` test to `<=` (the session at the cutoff is ended) or `>`; the
    // `p.name == root.profile` test deleted; `w.client == owner` deleted; a root id outside
    // `s<n>` not failing closed; unreadable state not failing closed.
    #[test]
    fn s179_ac5_withdrawing_checks_cutoff_profile_client_and_fails_closed() {
        let mut k = setup();
        add(&mut k, 4, "p");
        add(&mut k, 5, "p");
        add(&mut k, 6, "p");
        put(
            &mut k.state,
            "withdrawing",
            &vec![cutoff_row("local/c", "p", 5)],
        );
        let (four, five, six) = (
            Record::load(&mut k.state, "s4").unwrap(),
            Record::load(&mut k.state, "s5").unwrap(),
            Record::load(&mut k.state, "s6").unwrap(),
        );
        assert!(k.withdrawing("local/c", &four));
        assert!(!k.withdrawing("local/c", &five), "at the cutoff runs on");
        assert!(!k.withdrawing("local/c", &six));
        assert!(!k.withdrawing("local/d", &four), "another client");
        let mut other = four.clone();
        other.profile = "other".into();
        assert!(!k.withdrawing("local/c", &other), "another profile");
        let mut odd = four.clone();
        odd.id = "x4".into();
        assert!(k.withdrawing("local/c", &odd), "an id of no number");
        k.state.put("withdrawing", b"broken".to_vec()).unwrap();
        assert!(k.withdrawing("local/c", &four));
    }

    // Mutants: the pending-ask match `c == client && p == profile` weakened to `||` or either
    // half deleted (another client's or another profile's pending allow is cancelled); the
    // entries `retain(e.profile != profile)` inverted or deleted; `access-fields` of another
    // profile deleted.
    #[test]
    fn s179_ac5_withdraw_touches_only_its_client_and_profile() {
        let mut k = setup();
        put(&mut k.state, "clients", &vec!["local/c", "local/d"]);
        let digest = access::digest(b"{}");
        let row = |name: &str| ProfileIndexEntry {
            name: name.into(),
            digest: digest.clone(),
            rev: 1,
            bytes: 2,
            offer: None,
            stale: false,
            gone: false,
        };
        put(&mut k.state, "profiles", &vec![row("p"), row("q")]);
        k.state.put("profile/q", b"{}".to_vec()).unwrap();
        put(
            &mut k.state,
            "access/local/c",
            &vec![
                AccessEntry {
                    profile: "p".into(),
                    digest: digest.clone(),
                    rev: 1,
                    skills: vec![],
                },
                AccessEntry {
                    profile: "q".into(),
                    digest: digest.clone(),
                    rev: 1,
                    skills: vec![],
                },
            ],
        );
        put(
            &mut k.state,
            "access/local/d",
            &vec![AccessEntry {
                profile: "p".into(),
                digest: digest.clone(),
                rev: 1,
                skills: vec![],
            }],
        );
        k.state
            .put("access-fields/local/c/q", b"{}".to_vec())
            .unwrap();
        k.state
            .put("access-fields/local/d/p", b"{}".to_vec())
            .unwrap();
        put(&mut k.state, "access/local/e", &Vec::<AccessEntry>::new());
        put(
            &mut k.state,
            "clients",
            &vec!["local/c", "local/d", "local/e"],
        );
        k.manage_allow("page", "local/e", "p").unwrap();
        k.manage_allow("page", "local/e", "q").unwrap();
        let asks: Vec<String> = read(&mut k.state, "access-asks").unwrap();
        assert_eq!(asks.len(), 2);
        k.manage_withdraw("page", "local/c", "p").unwrap();
        let left: Vec<String> = read(&mut k.state, "access-asks").unwrap();
        assert_eq!(left, asks, "another client's pending allows stay");
        let c = access::entries(&mut k.state, "local/c").unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].profile, "q");
        assert_eq!(access::entries(&mut k.state, "local/d").unwrap().len(), 1);
        assert!(k.state.get("access-fields/local/c/q").is_some());
        assert!(k.state.get("access-fields/local/d/p").is_some());
        // The same client's pending allow of the same profile is cancelled; another profile's
        // for that client is not.
        put(&mut k.state, "access/local/d", &Vec::<AccessEntry>::new());
        for a in asks {
            k.cancel_question(&a);
        }
        k.manage_allow("page", "local/d", "p").unwrap();
        k.manage_allow("page", "local/d", "q").unwrap();
        let asks: Vec<String> = read(&mut k.state, "access-asks").unwrap();
        assert_eq!(asks.len(), 2);
        k.manage_withdraw("page", "local/d", "p").unwrap();
        let left: Vec<String> = read(&mut k.state, "access-asks").unwrap();
        assert_eq!(left.len(), 1, "only the allow of p was cancelled");
        assert_eq!(left[0], asks[1]);
    }

    // Mutants: the `clients` check deleted (an unknown client is accepted) or `any` to `all`;
    // pushing "page" deleted (the page cannot withdraw itself); the profile check deleted or its
    // field changed; the reasons changed.
    #[test]
    fn s179_ac5_withdraw_names_the_field_it_refuses() {
        let mut k = setup();
        assert_eq!(
            reason_of(k.manage_withdraw("page", "local/nobody", "p").unwrap_err()),
            ("client".into(), "not a client of the kernel".into())
        );
        assert_eq!(
            reason_of(k.manage_withdraw("page", "local/c", "none").unwrap_err()),
            ("profile".into(), "no such profile".into())
        );
        assert!(k.state.get("withdrawing").is_none());
        k.state.put("next-id", b"1".to_vec()).unwrap();
        assert_eq!(k.manage_withdraw("page", "page", "p").unwrap(), 0);
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 0);
    }

    // Mutants: `ended + cascade > 16` to `>= 16` or `> 17`; `ended > 0` deleted (a first cascade
    // of 20 is refused to start, the batch ends nothing, and the timer never finishes); the
    // child count dropped from the cascade (`1 + children.len()` to `1`).
    #[test]
    fn s179_ac5_a_second_cascade_that_would_pass_16_waits_for_the_timer() {
        let mut k = setup();
        for n in 1..=20 {
            add(&mut k, n, "p");
        }
        let family = |k: &mut Kernel<MemState, FakeHost>, root: u64, kids: std::ops::Range<u64>| {
            let mut r = Record::load(&mut k.state, &format!("s{root}")).unwrap();
            r.children = kids.clone().map(|n| format!("s{n}")).collect();
            r.save(&mut k.state).unwrap();
            for n in kids {
                let mut c = Record::load(&mut k.state, &format!("s{n}")).unwrap();
                c.parent = Some(format!("s{root}"));
                c.save(&mut k.state).unwrap();
            }
        };
        family(&mut k, 1, 2..11); // a cascade of 10
        family(&mut k, 11, 12..21); // another of 10
        k.state.put("next-id", b"21".to_vec()).unwrap();
        assert_eq!(k.manage_withdraw("page", "local/c", "p").unwrap(), 10);
        for n in 1..=10 {
            assert!(!running(&mut k, &format!("s{n}")), "s{n}");
        }
        assert!(running(&mut k, "s11"), "the second cascade waits");
        k.withdraw_firing();
        for n in 11..=20 {
            assert!(!running(&mut k, &format!("s{n}")), "s{n}");
        }
        assert!(withdrawing_clients(&mut k.state, "p").unwrap().is_empty());
    }

    // Mutants: `withdraw_firing` doing nothing; taking the wrong row's profile; the cleanup
    // keeping a finished row (`left == 0` to `!= 0`) or dropping an unfinished one, and the
    // timer not re-armed while rows remain (or armed when none remain).
    #[test]
    fn s179_ac5_firing_finishes_the_first_row_and_rearms_only_while_rows_remain() {
        let mut k = setup();
        k.withdraw_firing();
        assert!(k.state.get("withdrawing").is_none());
        for n in 1..=17 {
            add(&mut k, n, "p");
        }
        k.state.put("next-id", b"18".to_vec()).unwrap();
        k.manage_withdraw("page", "local/c", "p").unwrap();
        assert!(running(&mut k, "s17"));
        k.host.calls.clear();
        k.withdraw_firing();
        assert!(!running(&mut k, "s17"));
        assert!(withdrawing_clients(&mut k.state, "p").unwrap().is_empty());
        assert!(
            !k.host
                .calls
                .iter()
                .any(|c| matches!(c, HostCall::TimerAfter { .. })),
            "no timer once every row is done"
        );
    }

    // Mutant (`ended += 1` for an already ended child, withdraw.rs:190): `+=` to `-=` or `*=`.
    // An OpenAI root's cancel stops the children it holds in `Child` calls itself, so each
    // counts through the else branch and a second cascade that would pass 16 must wait.
    #[test]
    fn s179_ac5_children_ended_by_their_root_count_toward_the_batch() {
        use crate::openai::run::LoopState;
        use crate::openai::tools::{Call, CallState};
        let mut k = setup();
        for n in 1..=17 {
            add(&mut k, n, "p");
        }
        let kids: Vec<String> = (2..=11).map(|n| format!("s{n}")).collect();
        let mut root = Record::load(&mut k.state, "s1").unwrap();
        root.backend = "openai".into();
        root.children = kids.clone();
        root.save(&mut k.state).unwrap();
        for id in &kids {
            let mut c = Record::load(&mut k.state, id).unwrap();
            c.parent = Some("s1".into());
            c.save(&mut k.state).unwrap();
        }
        let ls = LoopState {
            limits_compiled: true,
            calls: kids
                .iter()
                .map(|id| Call {
                    item: serde_json::json!({"call_id": format!("call-{id}")}),
                    st: CallState::Child {
                        session: id.clone(),
                    },
                })
                .collect(),
            ..LoopState::default()
        };
        put(&mut k.state, "loop/s1", &ls);
        // A second cascade of 6: 11 + 6 > 16, so it waits.
        let mut second = Record::load(&mut k.state, "s12").unwrap();
        second.children = (13..=17).map(|n| format!("s{n}")).collect();
        second.save(&mut k.state).unwrap();
        for n in 13..=17 {
            let mut c = Record::load(&mut k.state, &format!("s{n}")).unwrap();
            c.parent = Some("s12".into());
            c.save(&mut k.state).unwrap();
        }
        k.state.put("next-id", b"18".to_vec()).unwrap();
        k.manage_withdraw("page", "local/c", "p").unwrap();
        for n in 1..=11 {
            assert!(!running(&mut k, &format!("s{n}")), "s{n}");
        }
        assert!(running(&mut k, "s12"), "the second cascade waits");
    }
}
