//! Driven turn deadline and timer accounting (TECHNICAL 9.3 and 9.5).
//! A drive owns provider work; after it ends there is no provider stream to hold idle.

use agent_kernel::active::Slots;
use agent_kernel::*;

type K = Kernel<MemState, FakeHost>;
const P: &str = r#"{"mode":"manual","tools":["Read"],"max-turns":20}"#;
const NP: &str = r#"{"mode":"manual","tools":["Read"],"max-turns":20,"persist":false}"#;
const IN: &str = r#"[{"type":"text","text":"hi"}]"#;
const LIMIT: u64 = 1_800_000;

fn kernel() -> K {
    let mut st = MemState::new();
    st.put("profile/p", P.as_bytes().to_vec()).unwrap();
    st.put("profile/np", NP.as_bytes().to_vec()).unwrap();
    for who in ["alice", "bob"] {
        crate::fixture_access::put(&mut st, &format!("access/{who}"), br#"["p","np"]"#.to_vec())
            .unwrap();
    }
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    Kernel::new(
        st,
        FakeHost {
            generation: 1,
            now: 1000,
            ..FakeHost::default()
        },
    )
}

#[test]
fn s556_f1_1_plain_drive_end_has_no_extra_record_put() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "plain");
    let turn = begin(&mut k, "alice", &id);
    k.state.reset_counts();
    end(&mut k, "alice", &id, turn, DriveOutcome::Completed);
    assert_eq!(k.state.counts().puts, 8);
}
fn alloc(k: &mut K, owner: &str, key: &str) -> String {
    k.start(owner, key, "p", "{}", IN).unwrap().value
}
fn begin(k: &mut K, owner: &str, id: &str) -> u64 {
    k.drive_begin(owner, id).unwrap().turn
}
fn end(k: &mut K, owner: &str, id: &str, turn: u64, outcome: DriveOutcome) {
    k.drive_end(owner, id, turn, outcome).unwrap();
}
fn rec(k: &mut K, id: &str) -> Record {
    Record::load(&mut k.state, id).unwrap()
}
fn slots(k: &mut K) -> Slots {
    Slots::load(&mut k.state)
}
fn timers(k: &mut K, owner: &str) -> u32 {
    Usage::load(&mut k.state, &Usage::owner_key(owner)).timers
}
fn deadlines(k: &mut K, id: &str) -> Vec<u64> {
    rec(k, id)
        .deadlines
        .iter()
        .filter(|d| d.what == "turn-deadline")
        .map(|d| d.at)
        .collect()
}
fn host_calls(k: &K, from: usize) -> Vec<HostCall> {
    k.host.calls[from..]
        .iter()
        .filter(|c| !matches!(c, HostCall::Generation | HostCall::Request(_)))
        .cloned()
        .collect()
}
fn snapshot(k: &K) -> Vec<(String, Vec<u8>)> {
    k.state
        .entries()
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect()
}
fn check(k: &mut K, owners: &[&str]) {
    let held: Vec<Record> = k
        .state
        .entries()
        .filter(|(key, _)| key.starts_with("session/"))
        .map(|(_, v)| serde_json::from_slice(v).unwrap())
        .filter(|r: &Record| !r.deadlines.is_empty())
        .collect();
    assert_eq!(slots(k).timers as usize, held.len());
    for owner in owners {
        assert_eq!(
            timers(k, owner) as usize,
            held.iter().filter(|r| r.owner == *owner).count()
        );
    }
}

#[test]
fn ac1_allocation_is_state_only() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    assert!(deadlines(&mut k, &id).is_empty());
    assert_eq!(slots(&mut k).timers, 0);
    assert!(!k.host.calls.iter().any(|c| matches!(
        c,
        HostCall::StartProvider { .. } | HostCall::TimerAfter { .. }
    )));
}
#[test]
fn ac1_drive_sets_the_deadline_and_timer() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let from = k.host.calls.len();
    begin(&mut k, "alice", &id);
    assert_eq!(deadlines(&mut k, &id), vec![1000 + LIMIT]);
    assert_eq!(
        host_calls(&k, from),
        vec![HostCall::TimerAfter {
            id: format!("s/{id}"),
            delay_ms: LIMIT
        }]
    );
    assert_eq!(timers(&mut k, "alice"), 1);
    check(&mut k, &["alice"]);
}
#[test]
fn ac1_completed_drive_clears_the_deadline_and_timer() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let turn = begin(&mut k, "alice", &id);
    let from = k.host.calls.len();
    end(&mut k, "alice", &id, turn, DriveOutcome::Completed);
    assert!(rec(&mut k, &id).deadlines.is_empty());
    assert_eq!(
        host_calls(&k, from),
        vec![HostCall::TimerCancel {
            id: format!("s/{id}")
        }]
    );
    assert_eq!(slots(&mut k).timers, 0);
    check(&mut k, &["alice"]);
}
#[test]
fn ac1_failed_drive_clears_the_deadline() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let turn = begin(&mut k, "alice", &id);
    end(
        &mut k,
        "alice",
        &id,
        turn,
        DriveOutcome::Failed("provider-ended".into()),
    );
    assert!(rec(&mut k, &id).deadlines.is_empty());
    assert_eq!(slots(&mut k).timers, 0);
    assert!(matches!(
        rec(&mut k, &id).turn,
        Turn::Idle {
            stop: Stop::Failed { .. },
            ..
        }
    ));
}
#[test]
fn ac1_interrupted_drive_clears_the_deadline() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let turn = begin(&mut k, "alice", &id);
    end(&mut k, "alice", &id, turn, DriveOutcome::Interrupted);
    assert!(rec(&mut k, &id).deadlines.is_empty());
    assert_eq!(slots(&mut k).timers, 0);
    assert!(matches!(
        rec(&mut k, &id).turn,
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
}
#[test]
fn ac1_limit_stop_clears_the_deadline() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let turn = begin(&mut k, "alice", &id);
    end(
        &mut k,
        "alice",
        &id,
        turn,
        DriveOutcome::Limit("model-steps".into()),
    );
    assert!(rec(&mut k, &id).deadlines.is_empty());
    assert_eq!(slots(&mut k).timers, 0);
    assert!(
        matches!(rec(&mut k, &id).turn, Turn::Idle { stop: Stop::Stopped { ref limit }, .. } if limit == "model-steps")
    );
}
#[test]
fn ac1_queued_input_does_not_start_a_second_drive() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let turn = begin(&mut k, "alice", &id);
    k.say("alice", &id, "q", "next").unwrap();
    assert_eq!(deadlines(&mut k, &id), vec![1000 + LIMIT]);
    assert_eq!(k.drive_begin("alice", &id).unwrap_err().code(), "busy");
    end(&mut k, "alice", &id, turn, DriveOutcome::Completed);
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
}
#[test]
fn ac1_later_drive_gets_a_new_deadline() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let turn = begin(&mut k, "alice", &id);
    end(&mut k, "alice", &id, turn, DriveOutcome::Completed);
    k.host.now = 5000;
    k.say("alice", &id, "q", "next").unwrap();
    begin(&mut k, "alice", &id);
    assert_eq!(deadlines(&mut k, &id), vec![5000 + LIMIT]);
    assert_eq!(slots(&mut k).timers, 1);
    check(&mut k, &["alice"]);
}
#[test]
fn ac2_say_only_queues_and_does_not_arm_timer() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let from = k.host.calls.len();
    k.say("alice", &id, "q", "next").unwrap();
    assert!(deadlines(&mut k, &id).is_empty());
    assert_eq!(host_calls(&k, from), vec![]);
    assert_eq!(k.queued("alice", &id).unwrap().len(), 2);
}
#[test]
fn ac2_interrupt_replacement_releases_timer() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    let from = k.host.calls.len();
    k.interrupt("alice", &id, Some("again")).unwrap();
    assert!(deadlines(&mut k, &id).is_empty());
    assert!(host_calls(&k, from).contains(&HostCall::TimerCancel {
        id: format!("s/{id}")
    }));
    assert_eq!(slots(&mut k).timers, 0);
    check(&mut k, &["alice"]);
}
#[test]
fn ac2_cancel_releases_timer() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    k.cancel("alice", &id).unwrap();
    assert!(deadlines(&mut k, &id).is_empty());
    assert_eq!(timers(&mut k, "alice"), 0);
    check(&mut k, &["alice"]);
}
#[test]
fn ac2_delete_releases_timer() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    let from = k.host.calls.len();
    k.delete("alice", &id).unwrap();
    assert!(Record::load(&mut k.state, &id).is_none());
    assert!(host_calls(&k, from).contains(&HostCall::TimerCancel {
        id: format!("s/{id}")
    }));
    assert_eq!(slots(&mut k).timers, 0);
    check(&mut k, &["alice"]);
}
#[test]
fn ac2_remaining_deadline_rearms_the_timer() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let turn = begin(&mut k, "alice", &id);
    let mut r = rec(&mut k, &id);
    r.deadlines.push(Deadline {
        what: "retry".into(),
        at: 1000 + 300_000,
    });
    r.save(&mut k.state).unwrap();
    let from = k.host.calls.len();
    end(&mut k, "alice", &id, turn, DriveOutcome::Completed);
    assert_eq!(
        host_calls(&k, from),
        vec![HostCall::TimerAfter {
            id: format!("s/{id}"),
            delay_ms: 300_000
        }]
    );
    assert_eq!(slots(&mut k).timers, 1);
    check(&mut k, &["alice"]);
}
#[test]
fn ac3_early_firing_rearms_and_changes_no_state() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    k.host.now = 2000;
    let before = snapshot(&k);
    let from = k.host.calls.len();
    k.timer(&format!("s/{id}"));
    assert_eq!(snapshot(&k), before);
    assert_eq!(
        host_calls(&k, from),
        vec![HostCall::TimerAfter {
            id: format!("s/{id}"),
            delay_ms: LIMIT - 1000
        }]
    );
}
#[test]
fn ac3_due_firing_stops_turn_and_releases_timer() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    let turn = begin(&mut k, "alice", &id);
    k.host.now = 1000 + LIMIT;
    k.timer(&format!("s/{id}"));
    assert!(
        matches!(rec(&mut k, &id).turn, Turn::Idle { stop: Stop::Stopped { ref limit }, .. } if limit == "turn-deadline")
    );
    assert!(!rec(&mut k, &id).drive_active);
    assert_eq!(slots(&mut k).timers, 0);
    assert_eq!(
        k.drive_end("alice", &id, turn, DriveOutcome::Completed)
            .unwrap_err()
            .code(),
        "busy"
    );
}
#[test]
fn ac3_due_firing_keeps_queued_input_for_later_drive() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    k.say("alice", &id, "q", "later").unwrap();
    k.host.now = 1000 + LIMIT;
    k.timer(&format!("s/{id}"));
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    assert_eq!(begin(&mut k, "alice", &id), 2);
}
#[test]
fn ac3_deleted_session_firing_changes_nothing() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    k.delete("alice", &id).unwrap();
    let before = snapshot(&k);
    k.timer(&format!("s/{id}"));
    k.timer("s/never-was");
    assert_eq!(snapshot(&k), before);
}
#[test]
fn ac3_due_retry_does_not_release_active_drive() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    let mut r = rec(&mut k, &id);
    r.deadlines.push(Deadline {
        what: "retry".into(),
        at: 2000,
    });
    r.save(&mut k.state).unwrap();
    k.host.now = 2000;
    k.timer(&format!("s/{id}"));
    assert!(rec(&mut k, &id).drive_active);
    assert_eq!(deadlines(&mut k, &id), vec![1000 + LIMIT]);
    assert_eq!(slots(&mut k).timers, 1);
    check(&mut k, &["alice"]);
}
#[test]
fn ac4_persist_false_still_has_kernel_turn_deadline() {
    let mut k = kernel();
    let id = k.start("alice", "k1", "np", "{}", IN).unwrap().value;
    begin(&mut k, "alice", &id);
    assert_eq!(deadlines(&mut k, &id), vec![1000 + LIMIT]);
    k.host.now = 1000 + LIMIT;
    k.timer(&format!("s/{id}"));
    assert_eq!(slots(&mut k).timers, 0);
}
#[test]
fn ac5_kernel_timer_cap_refuses_second_drive_without_consuming_input() {
    let mut k = kernel();
    k.limits.timers = 1;
    let a = alloc(&mut k, "alice", "k1");
    let b = alloc(&mut k, "bob", "k1");
    begin(&mut k, "alice", &a);
    assert_eq!(k.drive_begin("bob", &b).unwrap_err().code(), "busy");
    assert_eq!(k.queued("bob", &b).unwrap().len(), 1);
    assert!(deadlines(&mut k, &b).is_empty());
    assert_eq!(slots(&mut k).timers, 1);
    check(&mut k, &["alice", "bob"]);
}
#[test]
fn ac5_owner_timer_cap_refuses_only_that_owner() {
    let mut k = kernel();
    k.limits.owner_timers = 1;
    let a = alloc(&mut k, "alice", "k1");
    let b = alloc(&mut k, "alice", "k2");
    let c = alloc(&mut k, "bob", "k1");
    begin(&mut k, "alice", &a);
    assert_eq!(k.drive_begin("alice", &b).unwrap_err().code(), "busy");
    assert_eq!(k.queued("alice", &b).unwrap().len(), 1);
    begin(&mut k, "bob", &c);
    assert_eq!(slots(&mut k).timers, 2);
    check(&mut k, &["alice", "bob"]);
}
#[test]
fn ac5_freed_slot_can_be_used_by_next_drive() {
    let mut k = kernel();
    k.limits.owner_timers = 1;
    let a = alloc(&mut k, "alice", "k1");
    let b = alloc(&mut k, "alice", "k2");
    let turn = begin(&mut k, "alice", &a);
    assert_eq!(k.drive_begin("alice", &b).unwrap_err().code(), "busy");
    end(&mut k, "alice", &a, turn, DriveOutcome::Completed);
    begin(&mut k, "alice", &b);
    assert_eq!(deadlines(&mut k, &b), vec![1000 + LIMIT]);
    check(&mut k, &["alice"]);
}
#[test]
fn ac6_owner_and_kernel_counts_follow_two_sessions() {
    let mut k = kernel();
    let a = alloc(&mut k, "alice", "k1");
    let b = alloc(&mut k, "bob", "k1");
    let turn = begin(&mut k, "alice", &a);
    begin(&mut k, "bob", &b);
    assert_eq!(slots(&mut k).timers, 2);
    check(&mut k, &["alice", "bob"]);
    end(&mut k, "alice", &a, turn, DriveOutcome::Completed);
    assert_eq!(slots(&mut k).timers, 1);
    assert_eq!(timers(&mut k, "bob"), 1);
    check(&mut k, &["alice", "bob"]);
}
#[test]
fn ac7_restart_cleans_stale_drive_without_provider_cancel() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    k.host.generation = 2;
    k.host.now = 1000 + LIMIT;
    let from = k.host.calls.len();
    k.timer(&format!("s/{id}"));
    assert!(host_calls(&k, from)
        .iter()
        .all(|c| !matches!(c, HostCall::CancelStream { .. })));
    assert!(!rec(&mut k, &id).drive_active);
    assert_eq!(slots(&mut k).timers, 0);
    check(&mut k, &["alice"]);
}
#[test]
fn ac7_unrelated_failed_call_keeps_timer_counts() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    begin(&mut k, "alice", &id);
    k.host.generation = 2;
    k.say("bob-none", "x", "k", "y").unwrap_err();
    assert_eq!(slots(&mut k).timers, 1);
    assert_eq!(timers(&mut k, "alice"), 1);
    assert_eq!(deadlines(&mut k, &id), vec![1000 + LIMIT]);
}
#[test]
fn ac8_non_owner_cannot_claim_or_end_drive() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    assert_eq!(k.drive_begin("bob", &id).unwrap_err().code(), "not-owner");
    let turn = begin(&mut k, "alice", &id);
    assert_eq!(
        k.drive_end("bob", &id, turn, DriveOutcome::Completed)
            .unwrap_err()
            .code(),
        "not-owner"
    );
    assert!(rec(&mut k, &id).drive_active);
    assert_eq!(timers(&mut k, "alice"), 1);
}
#[test]
fn ac9_failed_allocation_has_no_provider_or_timer_effect() {
    let mut k = kernel();
    alloc(&mut k, "alice", "k1");
    k.limits.account_bytes = Usage::load(&mut k.state, "quota").bytes + 1;
    k.limits.reserve_bytes = 0;
    let from = k.host.calls.len();
    assert!(matches!(
        k.start("bob", "k1", "p", "{}", IN),
        Err(KernelError::Quota(_))
    ));
    assert!(host_calls(&k, from).is_empty());
    assert_eq!(slots(&mut k).timers, 0);
}
#[test]
fn ac9_failed_say_has_no_provider_or_timer_effect() {
    let mut k = kernel();
    let id = alloc(&mut k, "alice", "k1");
    k.limits.account_bytes = Usage::load(&mut k.state, "quota").bytes + 1;
    k.limits.reserve_bytes = 0;
    let from = k.host.calls.len();
    assert!(matches!(
        k.say("alice", &id, "q", &"x".repeat(2000)),
        Err(KernelError::Quota(_))
    ));
    assert!(host_calls(&k, from).is_empty());
    assert_eq!(slots(&mut k).timers, 0);
}
