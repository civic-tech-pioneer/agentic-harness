//! S26-2: the kernel tracks its provider streams (TECHNICAL 9.1 `stream/<id>`, 9.4, 9.5 "Slots", R4).

use agent_kernel::active::Slots;
use agent_kernel::*;
use serde_json::Value;

type K = Kernel<MemState, FakeHost>;

const P: &str = r#"{"mode":"manual","tools":["Read"],"max-turns":20}"#;
const NP: &str = r#"{"mode":"manual","tools":["Read"],"max-turns":20,"persist":false}"#;
const IN: &str = r#"[{"type":"text","text":"hi"}]"#;

fn kernel() -> K {
    let mut st = MemState::new();
    st.put("profile/p", P.as_bytes().to_vec()).unwrap();
    st.put("profile/np", NP.as_bytes().to_vec()).unwrap();
    for who in ["alice", "bob", "carol"] {
        crate::fixture_access::put(&mut st, &format!("access/{who}"), br#"["p","np"]"#.to_vec())
            .unwrap();
    }
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    let host = FakeHost {
        generation: 1,
        now: 1000,
        ..FakeHost::default()
    };
    let mut k = Kernel::new(st, host);
    k.limits.owner_sessions = 64;
    k
}

fn start(k: &mut K, owner: &str, key: &str) -> String {
    k.start(owner, key, "p", "{}", IN).unwrap().value
}

fn idle(stop: Stop) -> ProviderEvent {
    ProviderEvent::Turn(Turn::Idle {
        stop,
        seconds: None,
        tools: None,
        tokens: None,
    })
}

fn requests(k: &K) -> Vec<Request> {
    k.host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::Request(r) => Some(r.clone()),
            _ => None,
        })
        .collect()
}

/// The provider streams the kernel got from `start_provider`, by the ids `FakeHost` gave them
/// (one counter for every stream it opens, `t1`, `t2`, ...).
fn opens(k: &K) -> Vec<String> {
    let mut n = 0;
    let mut out = Vec::new();
    for c in &k.host.calls {
        match c {
            HostCall::Open { .. } => n += 1,
            HostCall::StartProvider { .. } => {
                n += 1;
                out.push(format!("t{n}"));
            }
            _ => {}
        }
    }
    out
}

/// Gives the claimed drive a model session id, as `system/init` does.
fn init(k: &mut K, id: &str) -> u64 {
    let turn = k.drive_begin("alice", id).unwrap().turn;
    k.drive_claude_event(
        "alice",
        id,
        turn,
        ProviderEvent::ClaudeSession("c0ffee00-0000-4000-8000-000000000001".into()),
    )
    .unwrap();
    turn
}

/// Claims the next queued turn and checks the returned Claude launch intent.
fn claim_resume(k: &mut K, id: &str) -> (u64, bool) {
    let intent = k.drive_begin("alice", id).unwrap();
    let launch: Value = serde_json::from_str(intent.launch.as_deref().unwrap()).unwrap();
    (intent.turn, launch["session"]["resume"].is_string())
}

fn dump(k: &K) -> Vec<(String, Vec<u8>)> {
    k.state
        .entries()
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect()
}

fn rec(k: &mut K, id: &str) -> Record {
    Record::load(&mut k.state, id).unwrap()
}

fn usage(k: &mut K, owner: &str) -> Usage {
    Usage::load(&mut k.state, &Usage::owner_key(owner))
}

fn driven_sessions(k: &K, boot: u64) -> Vec<String> {
    k.state
        .entries()
        .filter(|(key, v)| {
            key.starts_with("session/")
                && serde_json::from_slice::<Record>(v)
                    .is_ok_and(|rec| rec.drive_active && rec.boot == boot)
        })
        .map(|(key, _)| key.trim_start_matches("session/").to_string())
        .collect()
}

/// AC4: the kernel's count and each owner's count track claimed Claude drives of this boot.
fn check(k: &mut K, owners: &[&str]) {
    let slots = Slots::load(&mut k.state);
    let live = driven_sessions(k, slots.boot);
    assert_eq!(slots.provider as usize, live.len(), "{live:?}");
    for o in owners {
        let mine = live.iter().filter(|id| rec(k, id).owner == *o).count();
        let u = usage(k, o);
        assert_eq!(u.provider_at(slots.boot) as usize, mine, "{o}");
    }
}

fn busy_text(e: KernelError) -> String {
    match e {
        KernelError::Busy(t) => t,
        other => panic!("not busy: {other:?}"),
    }
}

#[test]
fn ac1_start_prepares_and_drive_claim_reserves_provider_capacity() {
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    assert!(opens(&k).is_empty());
    assert!(rec(&mut k, &id).streams.is_empty());
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    let slots = Slots::load(&mut k.state);
    assert_eq!(slots.provider, 0);
    let u = usage(&mut k, "alice");
    assert_eq!(u.provider_at(slots.boot), 0);
    assert!(requests(&k).is_empty());
    let first = k.drive_begin("alice", &id).unwrap();
    assert_eq!(
        (first.session.as_str(), first.turn, first.input.as_str()),
        (id.as_str(), 1, IN)
    );
    assert!(first.launch.is_some());
    assert!(first.request.is_none());
    assert!(
        opens(&k).is_empty(),
        "the native drive returns a launch intent"
    );
    assert!(rec(&mut k, &id).drive_active);
    assert!(k.queued("alice", &id).unwrap().is_empty());
    assert_eq!(Slots::load(&mut k.state).provider, 1);
    assert_eq!(usage(&mut k, "alice").provider_at(slots.boot), 1);
    // The claimed turn, deadline, and transcript are charged to the owner.
    let r = rec(&mut k, &id);
    assert!(r.bytes > 0);
    assert!(usage(&mut k, "alice").bytes >= r.bytes);
    k.drive_end("alice", &id, first.turn, DriveOutcome::Completed)
        .unwrap();
    assert_eq!(Slots::load(&mut k.state).provider, 0);
    k.say("alice", &id, "k2", "again").unwrap();
    let second = k.drive_begin("alice", &id).unwrap();
    let launch: Value = serde_json::from_str(second.launch.as_deref().unwrap()).unwrap();
    assert!(!launch["session"]["resume"].is_string());
    k.say("alice", &id, "k3", "queued").unwrap();
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    assert!(opens(&k).is_empty());
    assert_eq!(Slots::load(&mut k.state).provider, 1);
    check(&mut k, &["alice"]);
}

#[test]
fn ac2_busy_at_eight_and_at_four_per_owner_waits_for_nothing() {
    let mut k = kernel();
    for n in 0..4 {
        let a = start(&mut k, "alice", &format!("a{n}"));
        let b = start(&mut k, "bob", &format!("b{n}"));
        k.drive_begin("alice", &a).unwrap();
        k.drive_begin("bob", &b).unwrap();
    }
    check(&mut k, &["alice", "bob"]);
    k.host.calls.clear();
    // Preparing work succeeds; claiming a ninth drive is refused before a write.
    let alice_next = start(&mut k, "alice", "a4");
    let carol_next = start(&mut k, "carol", "c0");
    let snap = dump(&k);
    let e = k.drive_begin("alice", &alice_next).unwrap_err();
    assert_eq!(busy_text(e), "8 provider streams");
    let e = k.drive_begin("carol", &carol_next).unwrap_err();
    assert_eq!(busy_text(e), "8 provider streams");
    assert_eq!(dump(&k), snap);
    assert!(requests(&k).is_empty() && opens(&k).is_empty());
    assert_eq!(k.queued("alice", &alice_next).unwrap().len(), 1);
    assert_eq!(k.queued("carol", &carol_next).unwrap().len(), 1);
    // free one of bob's: alice still holds 4
    let bob = rec(&mut k, "s2").id;
    k.delete("bob", &bob).unwrap();
    let snap = dump(&k);
    k.host.calls.clear();
    let e = k.drive_begin("alice", &alice_next).unwrap_err();
    assert_eq!(busy_text(e), "4 provider streams per owner");
    assert_eq!(dump(&k), snap);
    assert!(requests(&k).is_empty() && opens(&k).is_empty());
    // Carol takes the free slot; her refused preparation retains its input.
    k.drive_begin("carol", &carol_next).unwrap();
    let a0 = "s1";
    k.cancel("alice", a0).unwrap();
    let carol_second = start(&mut k, "carol", "c1");
    k.drive_begin("carol", &carol_second).unwrap();
    // A say queues; its drive claim is refused at eight.
    k.say("alice", a0, "say1", "more").unwrap();
    let snap = dump(&k);
    k.host.calls.clear();
    let e = k.drive_begin("alice", a0).unwrap_err();
    assert_eq!(busy_text(e), "8 provider streams");
    assert_eq!(dump(&k), snap);
    assert!(requests(&k).is_empty() && opens(&k).is_empty());
    assert_eq!(k.queued("alice", a0).unwrap().len(), 1);
    // The same queued input can be claimed after a slot becomes free.
    k.delete("carol", &carol_second).unwrap();
    assert_eq!(k.drive_begin("alice", a0).unwrap().input, "more");
    assert!(opens(&k).is_empty());
    check(&mut k, &["alice", "bob", "carol"]);
}

#[test]
fn ac2_a_say_that_queues_or_uses_a_live_stream_is_never_refused() {
    let mut k = kernel();
    k.limits.owner_provider = 8;
    let ids: Vec<String> = (0..8)
        .map(|n| start(&mut k, "alice", &format!("k{n}")))
        .collect();
    let turns: Vec<u64> = ids
        .iter()
        .map(|id| k.drive_begin("alice", id).unwrap().turn)
        .collect();
    // running: queues
    k.say("alice", &ids[0], "q", "queued").unwrap();
    // Completing a drive releases its slot; another say queues until the owner claims it.
    k.drive_end("alice", &ids[1], turns[1], DriveOutcome::Completed)
        .unwrap();
    k.say("alice", &ids[1], "r", "go").unwrap();
    assert_eq!(k.queued("alice", &ids[1]).unwrap().len(), 1);
    k.drive_begin("alice", &ids[1]).unwrap();
    assert_eq!(Slots::load(&mut k.state).provider, 8);
    assert!(opens(&k).is_empty());
    // the owner's cap, named
    k.limits.provider = 100;
    k.limits.owner_provider = 4;
    let x = start(&mut k, "alice", "x");
    let snap = dump(&k);
    let e = k.drive_begin("alice", &x).unwrap_err();
    // AGT-F-13 a taken cap is named, never waited on
    assert_eq!(busy_text(e), "4 provider streams per owner");
    assert_eq!(dump(&k), snap);
    // a setting names its own value
    k.limits.owner_provider = 9;
    k.limits.provider = 8;
    let e = k.drive_begin("alice", &x).unwrap_err();
    assert_eq!(busy_text(e), "8 provider streams");
    assert_eq!(dump(&k), snap);
    assert_eq!(k.queued("alice", &x).unwrap().len(), 1);
}

#[test]
fn ac3_drive_events_require_the_owner_session_and_claimed_turn() {
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.host.calls.clear();
    // Unknown sessions and other owners cannot inject provider events.
    k.state.reset_counts();
    let snap = dump(&k);
    assert_eq!(
        k.drive_claude_event("alice", "nope", turn, idle(Stop::Completed))
            .unwrap_err(),
        KernelError::UnknownSession("nope".into())
    );
    assert_eq!(
        k.drive_claude_event("bob", &id, turn, idle(Stop::Completed))
            .unwrap_err(),
        KernelError::NotOwner
    );
    assert_eq!(dump(&k), snap);
    assert!(k.host.calls.is_empty());
    assert_eq!(k.state.counts().puts, 0);
    // The owner with the claimed turn can commit the event.
    let c = k
        .drive_claude_event("alice", &id, turn, idle(Stop::Completed))
        .unwrap();
    // the `turn` entry, then the turn item
    assert_eq!(c.pushes.len(), 2);
    assert_eq!(c.pushes[0].session, id);
    assert!(matches!(rec(&mut k, &id).turn, Turn::Idle { .. }));
}

#[test]
fn ac4_counts_follow_opens_ends_deletes_and_cancels() {
    let mut k = kernel();
    let a = start(&mut k, "alice", "k1");
    let b = start(&mut k, "alice", "k2");
    let c = start(&mut k, "bob", "k3");
    let d = start(&mut k, "bob", "k4");
    let a_turn = k.drive_begin("alice", &a).unwrap().turn;
    k.drive_begin("alice", &b).unwrap();
    k.drive_begin("bob", &c).unwrap();
    k.drive_begin("bob", &d).unwrap();
    check(&mut k, &["alice", "bob"]);
    k.drive_claude_event("alice", &a, a_turn, ProviderEvent::Ended)
        .unwrap();
    check(&mut k, &["alice", "bob"]);
    k.cancel("alice", &b).unwrap();
    check(&mut k, &["alice", "bob"]);
    k.delete("bob", &c).unwrap();
    check(&mut k, &["alice", "bob"]);
    // A say queues a later turn; its claim reserves capacity again.
    k.say("alice", &a, "s1", "x").unwrap();
    let later = k.drive_begin("alice", &a).unwrap();
    assert_eq!((later.turn, later.input.as_str()), (a_turn + 1, "x"));
    assert!(opens(&k).is_empty());
    check(&mut k, &["alice", "bob"]);
    k.delete("bob", &d).unwrap();
    k.delete("alice", &a).unwrap();
    k.delete("alice", &b).unwrap();
    check(&mut k, &["alice", "bob"]);
    assert_eq!(Slots::load(&mut k.state).provider, 0);
}

#[test]
fn ac5_ended_frees_the_slot_and_keys() {
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_claude_event(
        "alice",
        &id,
        turn,
        ProviderEvent::Out(adapters::Out::default()),
    )
    .unwrap();
    k.drive_claude_event("alice", &id, turn, ProviderEvent::Ended)
        .unwrap();
    assert!(!rec(&mut k, &id).drive_active);
    assert!(rec(&mut k, &id).streams.is_empty());
    assert_eq!(Slots::load(&mut k.state).provider, 0);
    let u = usage(&mut k, "alice");
    assert_eq!(u.provider_at(1), 0);
    // A stale event cannot publish or write after the drive ends.
    k.state.reset_counts();
    k.host.calls.clear();
    assert_eq!(
        k.drive_claude_event("alice", &id, turn, idle(Stop::Completed))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(k.state.counts().puts, 0);
    assert!(k.host.calls.is_empty());
}

#[test]
fn ac5_cancel_releases_at_once_and_delete_too() {
    let mut k = kernel();
    let a = start(&mut k, "alice", "k1");
    let b = start(&mut k, "alice", "k2");
    let a_turn = k.drive_begin("alice", &a).unwrap().turn;
    k.drive_begin("alice", &b).unwrap();
    assert_eq!(Slots::load(&mut k.state).provider, 2);
    k.cancel("alice", &a).unwrap();
    assert!(matches!(
        rec(&mut k, &a).turn,
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
    assert!(requests(&k).is_empty());
    assert!(!rec(&mut k, &a).drive_active);
    assert!(rec(&mut k, &a).streams.is_empty());
    assert_eq!(Slots::load(&mut k.state).provider, 1);
    // The cancelled drive's later event is refused and cannot write.
    let snap = dump(&k);
    assert_eq!(
        k.drive_claude_event("alice", &a, a_turn, ProviderEvent::Ended)
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(dump(&k), snap);
    k.delete("alice", &b).unwrap();
    assert_eq!(Slots::load(&mut k.state).provider, 0);
    assert_eq!(usage(&mut k, "alice").provider_at(1), 0);
    check(&mut k, &["alice"]);
}

#[test]
fn ac6_a_say_after_ended_cancel_and_restart_resumes() {
    // after Ended
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    let first = init(&mut k, &id);
    k.drive_end(
        "alice",
        &id,
        first,
        DriveOutcome::Failed("provider-ended".into()),
    )
    .unwrap();
    k.say("alice", &id, "s1", "x").unwrap();
    let (second, resume) = claim_resume(&mut k, &id);
    assert!(resume);
    assert!(opens(&k).is_empty());
    assert!(rec(&mut k, &id).streams.is_empty());
    // Every direct drive launches a provider, carrying the recorded model session id.
    k.drive_end("alice", &id, second, DriveOutcome::Completed)
        .unwrap();
    k.say("alice", &id, "s2", "y").unwrap();
    let (_, resume) = claim_resume(&mut k, &id);
    assert!(resume);
    assert!(opens(&k).is_empty());
    // after cancel
    k.cancel("alice", &id).unwrap();
    k.say("alice", &id, "s3", "z").unwrap();
    assert!(claim_resume(&mut k, &id).1);
    // after a restart: an idle session of an older boot
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    let first = init(&mut k, &id);
    k.drive_end("alice", &id, first, DriveOutcome::Completed)
        .unwrap();
    k.host.generation = 2;
    k.say("alice", &id, "s1", "x").unwrap();
    assert!(claim_resume(&mut k, &id).1);
    let r = rec(&mut k, &id);
    assert!(r.streams.is_empty());
    assert!(r.drive_active);
    assert!(k.state.get("stream/t1").is_none());
    assert_eq!(Slots::load(&mut k.state).provider, 1);
    assert_eq!(usage(&mut k, "alice").provider_at(2), 1);
    check(&mut k, &["alice"]);
}

#[test]
fn ac6_persist_false_and_resume_lost_start_fresh_and_unknown_resumes() {
    let mut k = kernel();
    let id = k.start("alice", "k1", "np", "{}", IN).unwrap().value;
    let first = init(&mut k, &id);
    k.drive_end("alice", &id, first, DriveOutcome::Completed)
        .unwrap();
    k.say("alice", &id, "s1", "x").unwrap();
    assert!(!claim_resume(&mut k, &id).1);
    assert!(opens(&k).is_empty());
    // resume-lost
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    let first = init(&mut k, &id);
    k.drive_claude_event("alice", &id, first, ProviderEvent::Turn(Turn::ResumeLost))
        .unwrap();
    k.say("alice", &id, "s1", "x").unwrap();
    assert!(
        !rec(&mut k, &id).drive_active,
        "resume-lost releases its claim"
    );
    assert!(!claim_resume(&mut k, &id).1);
    // unknown (R5)
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    let old = init(&mut k, &id);
    k.host.generation = 2;
    k.say("alice", &id, "s1", "x").unwrap();
    let (next, resume) = claim_resume(&mut k, &id);
    assert_eq!(next, old + 1);
    assert!(resume);
    assert_eq!(
        k.drive_claude_event("alice", &id, old, idle(Stop::Completed))
            .unwrap_err()
            .code(),
        "busy"
    );
    // unknown with `persist: false`: nothing to resume, a fresh session
    let mut k = kernel();
    let id = k.start("alice", "k1", "np", "{}", IN).unwrap().value;
    let old = init(&mut k, &id);
    k.host.generation = 2;
    k.say("alice", &id, "s1", "x").unwrap();
    assert!(rec(&mut k, &id).streams.is_empty());
    let (next, resume) = claim_resume(&mut k, &id);
    assert_eq!(next, old + 1);
    assert!(!resume);
}

#[test]
fn ac6_an_interrupt_replacement_claims_a_new_resuming_drive() {
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    init(&mut k, &id);
    k.cancel("alice", &id).unwrap();
    k.interrupt("alice", &id, Some("again")).unwrap();
    let (turn, resume) = claim_resume(&mut k, &id);
    assert!(resume);
    assert!(rec(&mut k, &id).streams.is_empty());
    check(&mut k, &["alice"]);
    let workspace = rec(&mut k, &id)
        .workspace
        .unwrap_or_else(|| "scratch".into());
    k.drive_claude_event("alice", &id, turn, ProviderEvent::Workspace(workspace))
        .unwrap();
    // Replacing an active direct drive invalidates its old claim and queues a new one.
    k.interrupt("alice", &id, Some("again")).unwrap();
    assert_eq!(
        k.drive_claude_event("alice", &id, turn, idle(Stop::Completed))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert!(claim_resume(&mut k, &id).1);
    assert!(opens(&k).is_empty());
}

#[test]
fn ac7_a_restart_decrements_no_count() {
    let mut k = kernel();
    let a = start(&mut k, "alice", "k1");
    let b = start(&mut k, "alice", "k2");
    let a_turn = k.drive_begin("alice", &a).unwrap().turn;
    k.drive_begin("alice", &b).unwrap();
    check(&mut k, &["alice"]);
    k.host.generation = 2;
    k.list("alice", None, 10).unwrap();
    assert_eq!(Slots::load(&mut k.state).provider, 0);
    // the owner's count is of the older boot, so it reads zero, and is stored as it was
    let u = usage(&mut k, "alice");
    assert_eq!((u.provider, u.slots_boot), (2, 1));
    assert_eq!(u.provider_at(2), 0);
    k.timer("restart");
    k.timer("restart");
    assert!(k.state.get("stream/t1").is_none());
    assert!(k.state.get("stream/t2").is_none());
    assert!(rec(&mut k, &a).streams.is_empty());
    assert!(!rec(&mut k, &a).drive_active);
    assert_eq!(
        k.drive_claude_event("alice", &a, a_turn, idle(Stop::Completed))
            .unwrap_err()
            .code(),
        "busy"
    );
    let u = usage(&mut k, "alice");
    assert_eq!((u.provider, u.slots_boot), (2, 1));
    assert_eq!(Slots::load(&mut k.state).provider, 0);
    // a stale record's delete frees nothing either
    k.delete("alice", &b).unwrap();
    assert_eq!(Slots::load(&mut k.state).provider, 0);
    assert_eq!(usage(&mut k, "alice").provider_at(2), 0);
}

#[test]
fn ac8_bounds() {
    let mut k = kernel();
    let id = start(&mut k, "alice", "k1");
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    // An empty event on a claimed drive reads bounded session/account state and writes nothing.
    k.state.reset_counts();
    k.drive_claude_event(
        "alice",
        &id,
        turn,
        ProviderEvent::Out(adapters::Out::default()),
    )
    .unwrap();
    assert!(k.state.get_keys().contains(&format!("session/{id}")));
    assert!(k.state.counts().gets <= 4, "{:?}", k.state.get_keys());
    assert_eq!(k.state.counts().puts, 0);
}

/// A state that logs each key written.
#[derive(Default)]
struct Spy {
    inner: MemState,
    puts: Vec<String>,
}

impl State for Spy {
    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.inner.get(key)
    }
    fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
        self.puts.push(key.to_string());
        self.inner.put(key, value)
    }
    fn delete(&mut self, key: &str) {
        self.inner.delete(key)
    }
}

#[test]
fn ac8_start_and_an_opening_say_write_slots_and_the_owner_account_once() {
    let mut st = Spy::default();
    st.put("profile/p", P.as_bytes().to_vec()).unwrap();
    crate::fixture_access::put(&mut st, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    let host = FakeHost {
        generation: 1,
        now: 1000,
        ..FakeHost::default()
    };
    let mut k = Kernel::new(st, host);
    let once = |k: &Kernel<Spy, FakeHost>| {
        for key in ["slots", "quota/alice"] {
            let n = k.state.puts.iter().filter(|x| *x == key).count();
            assert!(n <= 1, "{key} written {n} times");
        }
        assert_eq!(k.state.puts.iter().filter(|x| *x == "slots").count(), 1);
        assert_eq!(
            k.state.puts.iter().filter(|x| *x == "quota/alice").count(),
            1
        );
    };
    k.state.puts.clear();
    let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
    assert_eq!(k.state.puts.iter().filter(|x| *x == "slots").count(), 0);
    assert_eq!(
        k.state.puts.iter().filter(|x| *x == "quota/alice").count(),
        1
    );
    k.state.puts.clear();
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    once(&k);
    k.drive_end("alice", &id, turn, DriveOutcome::Completed)
        .unwrap();
    k.cancel("alice", &id).unwrap();
    k.state.puts.clear();
    k.say("alice", &id, "s1", "x").unwrap();
    assert_eq!(k.state.puts.iter().filter(|x| *x == "slots").count(), 0);
    assert_eq!(
        k.state.puts.iter().filter(|x| *x == "quota/alice").count(),
        1
    );
    k.state.puts.clear();
    k.drive_begin("alice", &id).unwrap();
    once(&k);
    assert_eq!(k.host.next_stream, 0);
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::StartProvider { .. })));
}
