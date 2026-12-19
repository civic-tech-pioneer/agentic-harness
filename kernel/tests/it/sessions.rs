//! Tests of the session calls on `MemState` with a fake host (TECHNICAL 2.3, 9.3, 16 case 67).

use agent_kernel::active::{self, Slots};
use agent_kernel::adapters::{Entry, Kind, Out};
use agent_kernel::*;
use serde_json::{json, Value};

type K = Kernel<MemState, FakeHost>;

const P: &str = r#"{"mode":"manual","tools":["Read"],"max-turns":20}"#;
const IN: &str = r#"[{"type":"text","text":"hi"}]"#;

fn kernel() -> K {
    let mut st = MemState::new();
    st.put("profile/p", P.as_bytes().to_vec()).unwrap();
    for who in ["alice", "bob"] {
        crate::fixture_access::put(&mut st, &format!("access/{who}"), br#"["p"]"#.to_vec())
            .unwrap();
    }
    // The host is at boot 1 and the kernel has seen it: no restart pass starts (R1).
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
    Kernel::new(st, host)
}

fn started(k: &mut K, owner: &str, key: &str) -> String {
    crate::fixture_access::put(
        &mut k.state,
        &format!("access/{owner}"),
        br#"["p"]"#.to_vec(),
    )
    .unwrap();
    let id = k.start(owner, key, "p", "{}", IN).unwrap().value;
    k.attach(owner, &id, 0).unwrap();
    id
}

/// The session's workspace is `/w`, so an `Edit` of `/w/a.rs` has a reach (9.6).
fn in_workspace(k: &mut K, id: &str) {
    let mut r = Record::load(&mut k.state, id).unwrap();
    r.folder = Some("/w".into());
    r.save(&mut k.state).unwrap();
}

fn rec(k: &mut K, id: &str) -> Record {
    Record::load(&mut k.state, id).unwrap()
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

fn entries(k: &mut K, owner: &str, id: &str) -> Vec<Value> {
    k.read(owner, id, 0, None, 256)
        .unwrap()
        .entries
        .iter()
        .map(|e| serde_json::from_str(e).unwrap())
        .collect()
}

fn snapshot(k: &mut K, keys: &[&str]) -> Vec<Option<Vec<u8>>> {
    keys.iter().map(|x| k.state.get(x)).collect()
}

fn ask(id: &str, kind: &str, expires: u64) -> ProviderEvent {
    ProviderEvent::Out(Out {
        entry: Some(Entry {
            kind: Kind::Ask,
            uuid: None,
            body: json!({"id": id, "kind": kind, "toolCallId": "t", "toolCall": {"toolCallId": "t", "title": "Edit"},
                "input": {"file_path": "/w/a.rs"}, "path": "/w/a.rs", "expires-at": expires}),
        }),
        ..Out::default()
    })
}

fn resolved(id: &str, by: &str, outcome: Option<&str>) -> ProviderEvent {
    ProviderEvent::Out(Out {
        resolved: Some(agent_kernel::adapters::Resolved {
            id: id.into(),
            by: by.into(),
            outcome: outcome.map(str::to_string),
            direct: true,
            raw: json!({"type": "ask-resolved", "id": id, "by": by}),
        }),
        ..Out::default()
    })
}

fn idle() -> ProviderEvent {
    ProviderEvent::Out(Out {
        idle: true,
        ..Out::default()
    })
}

fn completed() -> Turn {
    Turn::default()
}

#[test]
fn ac1_start_prepares_without_backend_effect() {
    let mut k = kernel();
    let id = k.start("alice", "prepare", "p", "{}", IN).unwrap().value;
    assert_eq!(
        id,
        k.start("alice", "prepare", "p", "{}", IN).unwrap().value
    );
    assert!(matches!(
        rec(&mut k, &id).turn,
        Turn::Idle {
            stop: Stop::AwaitingDrive,
            ..
        }
    ));
    assert_eq!(Queue::load(&mut k.state, &id).inputs.len(), 1);
    assert!(!k.host.calls.iter().any(|c| matches!(
        c,
        HostCall::StartProvider { .. } | HostCall::HttpsStart { .. }
    )));
}

#[test]
fn ac1_start_in_folder_prepares_without_provider_effect() {
    let mut k = kernel();
    let id = k
        .start_in_folder("alice", "folder", "p", "{}", IN, "/work")
        .unwrap()
        .value;
    assert_eq!(rec(&mut k, &id).requested_folder.as_deref(), Some("/work"));
    assert!(k.drive_begin("alice", &id).unwrap().launch.is_some());
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::StartProvider { .. })));
}

#[test]
fn ac2_drive_rechecks_pinned_profile_before_consuming_input() {
    let mut k = kernel();
    let id = k.start("alice", "prepare", "p", "{}", IN).unwrap().value;
    k.state
        .put("profile/p", br#"{"mode":"manual","tools":[]}"#.to_vec())
        .unwrap();
    assert_eq!(k.drive_begin("alice", &id).unwrap_err().code(), "refused");
    assert_eq!(Queue::load(&mut k.state, &id).inputs.len(), 1);
    assert_eq!(rec(&mut k, &id).drive_turn, 0);
}

#[test]
fn s591_p1_5_openai_drive_after_revocation_is_refused_and_keeps_the_input() {
    let mut k = kernel();
    k.state
        .put(
            "profile/p",
            br#"{"backend":"openai","model":"gpt-5"}"#.to_vec(),
        )
        .unwrap();
    crate::fixture_access::put(&mut k.state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    let id = k
        .start("alice", "openai-revoked", "p", "{}", IN)
        .unwrap()
        .value;
    k.state.delete("access/alice");
    assert_eq!(k.drive_begin("alice", &id).unwrap_err().code(), "refused");
    assert_eq!(Queue::load(&mut k.state, &id).inputs.len(), 1);
    assert_eq!(rec(&mut k, &id).drive_turn, 0);
}

#[test]
fn ac2_say_queues_and_drive_claims_once() {
    let mut k = kernel();
    let id = k.start("alice", "prepare", "p", "{}", IN).unwrap().value;
    k.say("alice", &id, "next", IN).unwrap();
    assert_eq!(Queue::load(&mut k.state, &id).inputs.len(), 2);
    assert_eq!(k.drive_begin("bob", &id).unwrap_err().code(), "not-owner");
    let intent = k.drive_begin("alice", &id).unwrap();
    assert_eq!(
        (intent.turn, intent.backend, intent.input.as_str()),
        (1, Backend::Claude, IN)
    );
    assert_eq!(k.drive_begin("alice", &id).unwrap_err().code(), "busy");
}

#[test]
fn ac3_failed_drive_is_idle_and_next_input_can_run() {
    let mut k = kernel();
    let id = k.start("alice", "prepare", "p", "{}", IN).unwrap().value;
    let intent = k.drive_begin("alice", &id).unwrap();
    k.drive_end(
        "alice",
        &id,
        intent.turn,
        DriveOutcome::Failed("provider-ended".into()),
    )
    .unwrap();
    assert!(matches!(
        rec(&mut k, &id).turn,
        Turn::Idle {
            stop: Stop::Failed { .. },
            ..
        }
    ));
    assert!(Queue::load(&mut k.state, &id).is_empty());
    k.say("alice", &id, "later", IN).unwrap();
    assert_eq!(k.drive_begin("alice", &id).unwrap().turn, 2);
}

#[test]
fn ac3_cancel_invalidates_drive_without_discarding_queued_input() {
    let mut k = kernel();
    let id = k.start("alice", "prepare", "p", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.say("alice", &id, "queued", IN).unwrap();
    k.cancel("alice", &id).unwrap();
    assert!(!rec(&mut k, &id).drive_active);
    assert_eq!(Queue::load(&mut k.state, &id).inputs.len(), 1);
    assert_eq!(
        k.drive_end("alice", &id, turn, DriveOutcome::Completed)
            .unwrap_err()
            .code(),
        "busy"
    );
}

#[test]
fn ac2_openai_drive_intent_has_responses_request() {
    let mut k = kernel();
    k.state
        .put(
            "profile/p",
            br#"{"backend":"openai","model":"gpt-5"}"#.to_vec(),
        )
        .unwrap();
    crate::fixture_access::put(&mut k.state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    let id = k.start("alice", "openai", "p", "{}", IN).unwrap().value;
    let intent = k.drive_begin("alice", &id).unwrap();
    assert_eq!(intent.backend, Backend::Openai);
    assert!(intent.launch.is_none());
    let request: Value = serde_json::from_str(intent.request.as_deref().unwrap()).unwrap();
    assert_eq!(request["account"], "openai");
    assert_eq!(request["url"], "https://api.openai.com/v1/responses");
    let body: Value = serde_json::from_str(request["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["model"], "gpt-5");
    assert!(!body["input"].as_array().unwrap().is_empty());
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::HttpsStart { .. })));
}

#[test]
fn ac1_start_makes_the_record_and_everything_it_names() {
    let mut k = kernel();
    let c = k.start("alice", "k1", "p", "{}", IN).unwrap();
    assert_eq!(c.value, "s1");
    let r = rec(&mut k, "s1");
    assert_eq!(
        (r.owner.as_str(), r.profile.as_str(), r.backend.as_str()),
        ("alice", "p", "claude")
    );
    assert!(matches!(
        r.turn,
        Turn::Idle {
            stop: Stop::AwaitingDrive,
            ..
        }
    ));
    assert_eq!(r.active_page, None);
    let page: Vec<String> = serde_json::from_slice(&k.state.get("owner/alice/0").unwrap()).unwrap();
    assert_eq!(page, ["s1"]);
    let es = entries(&mut k, "alice", "s1");
    assert_eq!(es.len(), 2);
    assert_eq!(es[0]["kind"], "message");
    assert_eq!(es[0]["body"]["role"], "user");
    assert_eq!(
        es[0]["body"]["content"],
        serde_json::from_str::<Value>(IN).unwrap()
    );
    assert_eq!(es[1]["kind"], "turn");
    assert_eq!(
        es[1]["body"],
        json!({"state": "idle", "stop": {"kind": "awaiting-drive"}})
    );
    assert!(requests(&k).is_empty());
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::StartProvider { .. })));
    assert_eq!(
        c.pushes
            .iter()
            .map(|p| p.value.clone())
            .filter(|v| v["type"] != "entry")
            .collect::<Vec<_>>(),
        [json!({"type": "turn", "state": {"state": "idle", "stop": {"kind": "awaiting-drive"}}})]
    );
    assert!(active::read_page(&mut k.state, 0).is_empty());
    assert_eq!(Slots::load(&mut k.state).active, [0, 0, 0, 0]);
    assert_eq!(Queue::load(&mut k.state, "s1").inputs[0].input, IN);
}

#[test]
fn ac1_absent_or_refused_profile_writes_nothing() {
    let mut k = kernel();
    k.state
        .put("profile/bad", br#"{"tools":["Nope("]}"#.to_vec())
        .unwrap();
    k.state.reset_counts();
    let e = k.start("alice", "k", "none", "{}", IN).unwrap_err();
    let KernelError::Refused(rs) = e else {
        panic!()
    };
    assert_eq!(rs.len(), 1);
    assert_eq!(rs[0].field, "profile");
    assert!(matches!(
        k.start("alice", "k", "p", r#"{"mode":"dont-ask"}"#, IN),
        Err(KernelError::Refused(_))
    ));
    assert!(matches!(
        k.start("alice", "k", "bad", "{}", IN),
        Err(KernelError::Refused(_))
    ));
    assert_eq!(k.state.counts().puts, 0);
    assert!(requests(&k).is_empty());
}

#[test]
fn ac2_same_key_replays_and_changes_nothing() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k1");
    k.drive_begin("alice", &id).unwrap();
    let keys = [
        "slots",
        "session/s1",
        "owner/alice/0",
        "queue/s1",
        "active/0",
        "key/alice/k1",
        "entries/s1/0",
    ];
    let before = snapshot(&mut k, &keys);
    let n = requests(&k).len();
    let again = k.start("alice", "k1", "p", "{}", "other").unwrap();
    assert_eq!(again.value, id); // AGT-F-6 the first result, nothing changed
    assert!(again.pushes.is_empty());
    assert_eq!(snapshot(&mut k, &keys), before);
    assert_eq!(requests(&k).len(), n);
    assert_eq!(k.host.next_id, 1);
    // say and answer
    let a = k.say("alice", &id, "k2", "x").unwrap();
    let before = snapshot(
        &mut k,
        &keys
            .iter()
            .chain(&["key/alice/k2"])
            .copied()
            .collect::<Vec<_>>(),
    );
    let b = k.say("alice", &id, "k2", "y").unwrap();
    assert_eq!(a.value, b.value);
    assert_eq!(
        snapshot(
            &mut k,
            &keys
                .iter()
                .chain(&["key/alice/k2"])
                .copied()
                .collect::<Vec<_>>()
        ),
        before
    );
    k.provider(&id, ask("a1", "ask", 5000)).unwrap();
    k.answer("alice", &id, "k3", "a1", r#"{"allow":true}"#)
        .unwrap();
    let n = requests(&k).len();
    let before = snapshot(&mut k, &["session/s1", "entries/s1/0"]);
    k.answer("alice", &id, "k3", "a1", r#"{"allow":true}"#)
        .unwrap();
    assert_eq!(snapshot(&mut k, &["session/s1", "entries/s1/0"]), before);
    assert_eq!(requests(&k).len(), n);
}

#[test]
fn ac2_long_key_and_other_owner_and_failed_calls_keep_no_key() {
    let mut k = kernel();
    let long = "k".repeat(257);
    assert_eq!(
        k.start("alice", &long, "p", "{}", IN).unwrap_err(),
        KernelError::TooLarge(256)
    );
    assert_eq!(
        k.say("alice", "s1", &long, "x").unwrap_err(),
        KernelError::TooLarge(256)
    );
    assert_eq!(
        k.answer("alice", "s1", &long, "a", "{}").unwrap_err(),
        KernelError::TooLarge(256)
    );
    assert!(k.start("alice", &"k".repeat(256), "p", "{}", IN).is_ok());
    let a = started(&mut k, "alice", "same");
    let b = started(&mut k, "bob", "same");
    assert_ne!(a, b);
    k.drive_begin("alice", &a).unwrap();
    // a failed call stores no key: too-large input, then the retry succeeds
    let big = "x".repeat(262_145);
    assert_eq!(
        k.say("alice", &a, "kk", &big).unwrap_err(),
        KernelError::TooLarge(262_144)
    );
    assert!(k.state.get("key/alice/kk").is_none());
    // queue full, then room again
    for i in 0..32 {
        k.say("alice", &a, &format!("q{i}"), "x").unwrap();
    }
    assert_eq!(
        k.say("alice", &a, "kk", "x").unwrap_err(),
        KernelError::QueueFull
    );
    assert!(k.state.get("key/alice/kk").is_none());
    k.unqueue("alice", &a, 2).unwrap();
    assert!(k.say("alice", &a, "kk", "x").is_ok());
    // a refused start stores no key
    assert!(k.start("alice", "pk", "none", "{}", IN).is_err());
    assert!(k.state.get("key/alice/pk").is_none());
}

#[test]
fn ac3_say_starts_on_idle_unknown_resume_lost_and_queues_while_active() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.drive_begin("alice", &id).unwrap();
    // running: queues
    let c = k.say("alice", &id, "a", "one").unwrap();
    assert_eq!(c.value, 2);
    assert_eq!(c.pushes[0].value["entry"]["kind"], "message");
    assert_eq!(
        c.pushes[0].value["entry"]["body"]["content"][0]["text"],
        "one"
    );
    assert_eq!(
        c.pushes[1].value,
        json!({"type": "queue", "inputs": [{"n": 2, "input": "one"}]})
    );
    assert_eq!(k.say("alice", &id, "b", "two").unwrap().value, 3);
    // S35: the start sent no turn request, and queueing sends none.
    assert_eq!(requests(&k).len(), 0);
    assert_eq!(
        k.queued("alice", &id).unwrap(), // AGT-F-41 the owner sees the queued inputs
        [
            Queued {
                n: 2,
                input: "one".into()
            },
            Queued {
                n: 3,
                input: "two".into()
            }
        ]
    );
    let c = k.unqueue("alice", &id, 2).unwrap();
    assert_eq!(
        c.pushes.iter().map(|p| p.value.clone()).collect::<Vec<_>>(),
        [json!({"type": "queue", "inputs": [{"n": 3, "input": "two"}]})]
    );
    assert_eq!(
        k.unqueue("alice", &id, 2).unwrap_err(),
        KernelError::UnknownInput(2) // AGT-F-41 an input taken out is gone
    );
    k.unqueue("alice", &id, 3).unwrap();
    for t in [completed(), Turn::Unknown, Turn::ResumeLost] {
        let mut k = kernel();
        let id = started(&mut k, "alice", "k");
        let first = k.drive_begin("alice", &id).unwrap().turn;
        k.drive_end("alice", &id, first, DriveOutcome::Completed)
            .unwrap();
        let mut r = rec(&mut k, &id);
        r.turn = t;
        r.save(&mut k.state).unwrap();
        let n0 = requests(&k).len();
        let c = k.say("alice", &id, "s", "go").unwrap();
        assert_eq!(requests(&k).len(), n0);
        assert_eq!(k.queued("alice", &id).unwrap()[0].n, c.value);
        let intent = k.drive_begin("alice", &id).unwrap();
        assert_eq!(intent.input, "go");
        assert_eq!(
            rec(&mut k, &id).turn,
            Turn::Running {
                since: 1000,
                activity: None
            }
        );
        k.drive_end("alice", &id, intent.turn, DriveOutcome::Completed)
            .unwrap();
    }
}

#[test]
fn ac3_queue_limits() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.drive_begin("alice", &id).unwrap();
    let big = "x".repeat(262_144);
    assert_eq!(
        k.say("alice", &id, "k8", &"x".repeat(262_145)).unwrap_err(),
        KernelError::TooLarge(262_144) // AGT-F-11 an input over the limit names it
    );
    assert_eq!(
        k.start("alice", "k9", "p", "{}", &"x".repeat(262_145))
            .unwrap_err(),
        KernelError::TooLarge(262_144)
    );
    for i in 0..8 {
        k.say("alice", &id, &format!("b{i}"), &big).unwrap();
    }
    assert_eq!(
        k.say("alice", &id, "over", "x").unwrap_err(),
        KernelError::QueueFull
    );
    for i in 2..=9 {
        k.unqueue("alice", &id, i).unwrap();
    }
    // AGT-F-11 32 inputs
    for i in 0..32 {
        k.say("alice", &id, &format!("c{i}"), "x").unwrap();
    }
    assert_eq!(
        k.say("alice", &id, "over", "x").unwrap_err(),
        KernelError::QueueFull
    );
}

#[test]
fn ac4_ask_waits_and_turn_end_starts_the_next_queued_input() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.drive_begin("alice", &id).unwrap();
    let c = k.provider(&id, ask("a1", "ask", 9000)).unwrap();
    assert_eq!(
        c.pushes
            .iter()
            .map(|p| p.value.clone())
            .filter(|v| v["type"] != "entry")
            .collect::<Vec<_>>(),
        [
            json!({"type": "turn", "state": {"state": "waiting", "asks": ["a1"], "expires-at": 9000}}) // AGT-F-10 the turn shows waiting for an answer
        ]
    );
    let c2 = k.provider(&id, ask("a2", "ask", 7000)).unwrap();
    assert_eq!(
        c2.pushes
            .iter()
            .find(|p| p.value["type"] == "turn")
            .unwrap()
            .value["state"],
        json!({"state": "waiting", "asks": ["a1", "a2"], "expires-at": 7000})
    );
    // a check opens but does not change the turn
    let c3 = k.provider(&id, ask("c1", "check", 1)).unwrap();
    // its `ask` entry goes out as an `entry` item and no turn item follows (S35-fix1)
    assert!(c3.pushes.iter().all(|p| p.value["type"] == "entry"));
    let r = rec(&mut k, &id);
    assert_eq!(
        r.open
            .iter()
            .map(|o| (o.id.as_str(), o.kind.as_str()))
            .collect::<Vec<_>>(),
        [("a1", "ask"), ("a2", "ask"), ("c1", "check")]
    );
    let es = entries(&mut k, "alice", &id);
    assert_eq!(es[r.open[0].i as usize - 1]["body"]["id"], "a1");
    // the turn ends with a queued input
    k.say("alice", &id, "q", "next").unwrap();
    let n0 = requests(&k).len();
    let c = k.provider(&id, ProviderEvent::Turn(completed())).unwrap();
    assert_eq!(requests(&k).len(), n0);
    assert_eq!(k.queued("alice", &id).unwrap()[0].input, "next");
    // The completed turn is published; the queued input waits for the next drive.
    assert_eq!(c.pushes.len(), 2);
    assert_eq!(c.pushes[0].value["type"], "entry");
    assert_eq!(c.pushes[1].value["state"]["state"], "idle");
    let intent = k.drive_begin("alice", &id).unwrap();
    assert_eq!(intent.input, "next");
    let es = entries(&mut k, "alice", &id);
    assert!(es
        .iter()
        .any(|e| e["kind"] == "message" && e["body"]["content"][0]["text"] == "next"));
    assert_eq!(es.last().unwrap()["body"]["state"], "running");
    assert_eq!(k.queued("alice", &id).unwrap(), []);
    // idle: true ends the turn
    let c = k.provider(&id, idle()).unwrap();
    assert_eq!(
        c.pushes
            .iter()
            .map(|p| p.value.clone())
            .filter(|v| v["type"] != "entry")
            .collect::<Vec<_>>(),
        [
            json!({"type": "turn", "state": {"state": "idle", "stop": {"kind": "completed"}, "seconds": 0}})
        ]
    );
    // activity is live only: pushed, never stored
    k.say("alice", &id, "again", "go").unwrap();
    k.drive_begin("alice", &id).unwrap();
    let t = Turn::Running {
        since: 1000,
        activity: Some(Activity::Compacting),
    };
    k.state.reset_counts();
    let c = k.provider(&id, ProviderEvent::Turn(t)).unwrap();
    assert_eq!(
        c.pushes[0].value["state"]["activity"],
        json!({"kind": "compacting"})
    );
    assert_eq!(k.state.counts().puts, 0);
}

#[test]
fn ac5_active_index_follows_the_turn() {
    let mut k = kernel();
    let id = k.start("alice", "k", "p", "{}", IN).unwrap().value;
    assert!(active::read_page(&mut k.state, 0).is_empty());
    assert_eq!(rec(&mut k, &id).active_page, None);
    k.state.reset_counts();
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    assert_eq!(rec(&mut k, &id).active_page, Some(0));
    assert_eq!(Slots::load(&mut k.state).active, [1, 0, 0, 0]);
    assert_eq!(page0(&mut k).as_slice(), std::slice::from_ref(&id));
    k.state.reset_counts();
    k.drive_end("alice", &id, turn, DriveOutcome::Completed)
        .unwrap();
    assert_eq!(rec(&mut k, &id).active_page, None);
    assert_eq!(Slots::load(&mut k.state).active, [0; 4]);
    assert!(active::read_page(&mut k.state, 0).is_empty());
    k.say("alice", &id, "s", "go").unwrap();
    assert_eq!(Slots::load(&mut k.state).active, [0; 4]);
    k.drive_begin("alice", &id).unwrap();
    assert_eq!(Slots::load(&mut k.state).active, [1, 0, 0, 0]);
}

#[test]
fn ac5_full_index_is_busy_and_writes_nothing() {
    let mut k = kernel();
    let first = started(&mut k, "alice", "k");
    let mut sl = Slots::load(&mut k.state);
    for i in 0..1024 {
        active::add(&mut k.state, &mut sl, &format!("x{i}"), 0).unwrap();
    }
    let second = k.start("alice", "k2", "p", "{}", IN).unwrap().value;
    let keys = [
        "slots",
        "session/s1",
        "session/s2",
        "queue/s1",
        "queue/s2",
        "active/0",
        "active/3",
    ];
    let before = snapshot(&mut k, &keys);
    let n = requests(&k).len();
    let e = k.drive_begin("alice", &second).unwrap_err();
    assert!(
        matches!(&e, KernelError::Busy(m) if m.contains("1024")),
        "{e:?}"
    );
    assert!(matches!(
        k.drive_begin("alice", &first),
        Err(KernelError::Busy(_))
    ));
    assert_eq!(snapshot(&mut k, &keys), before);
    assert_eq!(requests(&k).len(), n);
    let mut sl = Slots::load(&mut k.state);
    active::remove(&mut k.state, &mut sl, "x0", 0).unwrap();
    assert!(k.drive_begin("alice", &first).is_ok());
}

#[test]
fn ac6_answer_shapes_and_effects() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.drive_begin("alice", &id).unwrap();
    in_workspace(&mut k, &id);
    k.provider(&id, ask("a1", "ask", 5000)).unwrap();
    k.provider(&id, ask("a2", "ask", 6000)).unwrap();
    k.provider(&id, ask("c1", "check", 6000)).unwrap();
    for bad in [
        r#"{"none":true}"#,
        r#"{"deny":true,"for":"session"}"#,
        r#"{"allow":"yes"}"#,
        "{}",
        r#"{"allow":true,"deny":true}"#,
        r#"{"allow":true,"reason":"x"}"#,
        r#"{"allow":true,"for":"all"}"#,
        r#"{"allow":true,"for":"session","input":{}}"#,
        "[]",
        "nope",
    ] {
        let KernelError::Refused(rs) = k.answer("alice", &id, "kb", "a1", bad).unwrap_err() else {
            panic!("{bad}")
        };
        assert_eq!((rs.len(), rs[0].field.as_str()), (1, "decision"), "{bad}");
    }
    for bad_ask in ["nope", "c1"] {
        let KernelError::Refused(rs) = k
            .answer("alice", &id, "kb", bad_ask, r#"{"allow":true}"#)
            .unwrap_err()
        else {
            panic!()
        };
        assert_eq!(rs[0].field, "ask");
    }
    assert!(k.state.get("key/alice/kb").is_none());
    let n = requests(&k).len();
    let c = k
        .answer_begin(
            "alice",
            &id,
            "k1",
            "a1",
            r#"{"allow":true,"for":"session"}"#,
        )
        .unwrap();
    assert_eq!(requests(&k).len(), n);
    let intent = c.value.as_ref().expect("direct drive answer intent");
    assert_eq!(
        (intent.session.as_str(), intent.ask.as_str()),
        (id.as_str(), "a1")
    );
    assert!(matches!(intent.decision, AnswerDecision::Allow(_)));
    let r = rec(&mut k, &id);
    let es = entries(&mut k, "alice", &id);
    let at = es.iter().find(|e| e["kind"] == "allow").unwrap();
    let i = at["i"].as_u64().unwrap().to_string();
    assert_eq!(
        at["body"],
        json!({"id": i, "tool": "Edit", "key": "/w/**", "reach": "Edit(/w/**)", "given": true, "by": "owner"})
    );
    assert_eq!(
        r.allows,
        [Allow {
            id: i,
            tool: "Edit".into(),
            key: "/w/**".into()
        }]
    );
    assert_eq!(
        r.open.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
        ["a2", "c1"]
    );
    assert_eq!(
        c.pushes
            .iter()
            .find(|p| p.value["type"] == "turn")
            .unwrap()
            .value["state"],
        json!({"state": "waiting", "asks": ["a2"], "expires-at": 6000}) // AGT-F-42 the open ask says when it is denied unanswered
    );
    // the answer writes no decision entry: it is pending until the host resolves the ask
    let es = entries(&mut k, "alice", &id);
    assert!(es.iter().all(|e| e["body"].get("decision").is_none()));
    let p = &rec(&mut k, &id).pending_answers["a1"];
    assert_eq!(
        (p.outcome.as_str(), p.by.as_str(), p.for_.as_deref()),
        ("allow", "owner", Some("session"))
    );
    k.provider(&id, resolved("a1", "answered", Some("allow")))
        .unwrap();
    let es = entries(&mut k, "alice", &id);
    let dec = es.iter().rev().find(|e| e["kind"] == "ask").unwrap();
    assert_eq!(dec["body"]["id"], "a1");
    assert_eq!(
        dec["body"]["decision"],
        json!({"outcome": "allow", "by": "owner", "for": "session"})
    );
    assert_eq!(dec["body"]["toolCall"]["title"], "Edit");
    assert!(rec(&mut k, &id).pending_answers.is_empty());
    // the last ask: back to running
    let c = k
        .answer("alice", &id, "k2", "a2", r#"{"deny":true,"reason":"no"}"#)
        .unwrap();
    assert_eq!(
        c.pushes
            .iter()
            .find(|p| p.value["type"] == "turn")
            .unwrap()
            .value["state"]["state"],
        "running"
    );
    assert_eq!(
        rec(&mut k, &id).turn,
        Turn::Running {
            since: 1000,
            activity: None
        }
    );
    k.provider(&id, resolved("a2", "answered", Some("deny")))
        .unwrap();
    let es = entries(&mut k, "alice", &id);
    let dec = es.iter().rev().find(|e| e["kind"] == "ask").unwrap();
    assert_eq!(
        dec["body"]["decision"],
        json!({"outcome": "deny", "by": "owner", "reason": "no"})
    );
    // an answer to a decided ask
    assert!(matches!(
        k.answer("alice", &id, "k3", "a2", r#"{"allow":true}"#),
        Err(KernelError::Refused(_)) // AGT-F-15 a second answer is refused
    ));
}

#[test]
fn ac6_allows_over_the_limit_refuse_and_keep_the_ask_open() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    in_workspace(&mut k, &id);
    k.drive_claude_event("alice", &id, turn, ask("a1", "ask", 5000))
        .unwrap();
    let mut r = rec(&mut k, &id);
    for i in 0..64 {
        r.add_allow(Allow {
            id: i.to_string(),
            tool: "Edit".into(),
            key: format!("/w{i}/**"),
        })
        .unwrap();
    }
    r.save(&mut k.state).unwrap();
    let keys = ["session/s1", "entries/s1/0", "key/alice/k1"];
    let before = snapshot(&mut k, &keys);
    let n = requests(&k).len();
    assert_eq!(
        k.answer(
            "alice",
            &id,
            "k1",
            "a1",
            r#"{"allow":true,"for":"session"}"#
        )
        .unwrap_err(),
        KernelError::TooLarge(65_536)
    );
    assert_eq!(snapshot(&mut k, &keys), before);
    assert_eq!(requests(&k).len(), n);
    assert_eq!(rec(&mut k, &id).open.len(), 1);
    assert!(k
        .answer("alice", &id, "k1", "a1", r#"{"allow":true}"#)
        .is_ok());
}

#[test]
fn ac7_owner_checks_rename_read_delete_list() {
    let mut k = kernel();
    let a = started(&mut k, "alice", "k");
    let b = started(&mut k, "bob", "k");
    k.say("alice", &a, "q", "queued").unwrap();
    let id = a.as_str();
    assert_eq!(
        k.say("bob", id, "x", "y").unwrap_err(), // AGT-F-7 only the owner
        KernelError::NotOwner
    );
    assert_eq!(
        k.answer("bob", id, "x", "a", "{}").unwrap_err(),
        KernelError::NotOwner
    );
    assert_eq!(k.queued("bob", id).unwrap_err(), KernelError::NotOwner); // F-AGENT-6 a session is private to its client
    assert_eq!(k.unqueue("bob", id, 1).unwrap_err(), KernelError::NotOwner);
    assert_eq!(
        k.read("bob", id, 0, None, 5).unwrap_err(),
        KernelError::NotOwner
    );
    assert_eq!(k.rename("bob", id, "t").unwrap_err(), KernelError::NotOwner);
    assert_eq!(k.delete("bob", id).unwrap_err(), KernelError::NotOwner);
    assert_eq!(
        k.say("alice", "zz", "x", "y").unwrap_err(),
        KernelError::UnknownSession("zz".into())
    );
    assert_eq!(
        k.delete("alice", "zz").unwrap_err(),
        KernelError::UnknownSession("zz".into())
    );
    // rename
    assert_eq!(
        k.rename("alice", id, &"t".repeat(257)).unwrap_err(),
        KernelError::TooLarge(256)
    );
    k.rename("alice", id, "title").unwrap();
    // read is the transcript's read
    let p = k.read("alice", id, 0, None, 1).unwrap();
    assert_eq!(p.entries.len(), 1);
    assert_eq!(p.last, 3);
    assert!(k.read("alice", id, 0, None, 0).is_err());
    // list: the caller's only, writes nothing
    k.state.reset_counts();
    let l = k.list("alice", None, 10).unwrap();
    assert_eq!(k.state.counts().puts + k.state.counts().deletes, 0);
    assert_eq!(l.len(), 1);
    assert_eq!(
        (l[0].id.as_str(), l[0].title.as_str(), l[0].profile.as_str()),
        ("s1", "title", "p")
    );
    assert_eq!(l[0].backend, "claude");
    assert_eq!(
        serde_json::from_str::<Value>(&l[0].turn).unwrap()["state"],
        "idle"
    );
    assert_eq!(k.list("bob", None, 10).unwrap()[0].id, b); // AGT-F-7 list is the owner's own
    let c = started(&mut k, "alice", "k3");
    assert_eq!(k.list("alice", Some(id), 10).unwrap()[0].id, c);
    assert_eq!(k.list("alice", None, 1).unwrap().len(), 1);
    // delete: everything but the keys
    k.delete("alice", id).unwrap();
    for key in ["session/s1", "entries/s1/0", "queue/s1"] {
        assert!(k.state.get(key).is_none(), "{key}");
    }
    assert!(k.state.get("key/alice/k").is_some());
    assert!(k.state.get("key/alice/q").is_some());
    assert_eq!(
        k.list("alice", None, 10)
            .unwrap()
            .iter()
            .map(|s| s.id.clone())
            .collect::<Vec<_>>(),
        std::slice::from_ref(&c)
    );
    assert!(active::read_page(&mut k.state, 0).is_empty());
    assert_eq!(Slots::load(&mut k.state).active, [0, 0, 0, 0]);
    // the key still replays after the delete
    assert_eq!(k.start("alice", "k", "p", "{}", IN).unwrap().value, "s1"); // AGT-F-6 a deleted session's key stays used
}

#[test]
fn ac8_say_reads_no_more_on_a_long_transcript_than_on_a_fresh_one() {
    let gets = |long: bool| {
        let mut k = kernel();
        let id = started(&mut k, "alice", "k");
        k.provider(&id, ProviderEvent::Turn(completed())).unwrap();
        if long {
            for _ in 0..10_000 {
                let mut r = rec(&mut k, &id);
                let mut m = r.meta();
                let e = NewEntry {
                    kind: "message".into(),
                    uuid: None,
                    body: json!({"role": "agent", "content": []}),
                };
                Transcript::new(&mut k.state, &id, &mut m)
                    .append(&e, 1)
                    .unwrap();
                r.set_meta(&m);
                r.save(&mut k.state).unwrap();
            }
        }
        k.state.reset_counts();
        k.say("alice", &id, "k2", "x").unwrap();
        let keys = k.state.get_keys().to_vec();
        assert!(keys
            .iter()
            .all(|x| !x.starts_with("key/alice/") || x == "key/alice/k2"));
        let mut chunks: Vec<_> = keys.iter().filter(|x| x.starts_with("entries/")).collect();
        chunks.dedup();
        (k.state.counts().gets, chunks.len())
    };
    let (fresh, _) = gets(false);
    let (long, chunks_read) = gets(true);
    assert_eq!(chunks_read, 1, "only the last chunk is read");
    assert!(long <= fresh + 1, "{long} vs {fresh}"); // AGT-F-8 the work of a call is bounded
}

#[test]
fn ac2_a_key_of_another_call_kind_or_owner_is_refused_and_kept() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.say("alice", &id, "s", "x").unwrap();
    k.drive_claude_event("alice", &id, turn, ask("a1", "ask", 5000))
        .unwrap();
    k.answer("alice", &id, "a", "a1", r#"{"allow":true}"#)
        .unwrap();
    let keys = [
        "slots",
        "session/s1",
        "owner/alice/0",
        "queue/s1",
        "active/0",
        "key/alice/k",
        "key/alice/s",
        "key/alice/a",
        "entries/s1/0",
    ];
    let before = snapshot(&mut k, &keys);
    let n = requests(&k).len();
    let is_key = |e: KernelError| matches!(e, KernelError::Refused(r) if r.len() == 1 && r[0].field == "key");
    assert!(is_key(k.say("alice", &id, "k", "y").unwrap_err()));
    assert!(is_key(k.say("alice", &id, "a", "y").unwrap_err()));
    assert!(is_key(k.start("alice", "s", "p", "{}", IN).unwrap_err()));
    assert!(is_key(k.start("alice", "a", "p", "{}", IN).unwrap_err()));
    k.drive_claude_event("alice", &id, turn, ask("a2", "ask", 5000))
        .unwrap();
    let before2 = snapshot(&mut k, &keys);
    assert!(is_key(
        k.answer("alice", &id, "k", "a2", r#"{"allow":true}"#)
            .unwrap_err()
    ));
    assert!(is_key(
        k.answer("alice", &id, "s", "a2", r#"{"allow":true}"#)
            .unwrap_err()
    ));
    assert_eq!(snapshot(&mut k, &keys), before2);
    assert_eq!(before[5..8], before2[5..8]);
    assert_eq!(requests(&k).len(), n);
    assert_eq!(k.host.next_id, 1);
    // the first results still replay
    assert_eq!(k.start("alice", "k", "p", "{}", IN).unwrap().value, id);
    // The start input is item 1; the claimed drive leaves this say at item 2.
    assert_eq!(k.say("alice", &id, "s", "x").unwrap().value, 2);
    // owner "a" key "b/c" and owner "a/b" key "c" are separate keys (AC2 of S21-fix2)
    let x = started(&mut k, "a", "b/c");
    let y = started(&mut k, "a/b", "c");
    assert_ne!(x, y);
    assert_eq!(k.start("a", "b/c", "p", "{}", IN).unwrap().value, x);
}

#[test]
fn ac3_say_resumes_a_pause_with_no_time_and_queues_on_a_timed_one() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let first = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_end("alice", &id, first, DriveOutcome::Completed)
        .unwrap();
    let mut r = rec(&mut k, &id);
    r.turn = Turn::Paused { until: None };
    r.save(&mut k.state).unwrap();
    let listed = snapshot(&mut k, &["slots", "active/0"]);
    let n0 = requests(&k).len();
    k.host.now = 2000;
    k.state.reset_counts();
    let c = k.say("alice", &id, "s1", "go").unwrap();
    assert!(k.state.get_keys().iter().all(|x| !x.starts_with("active/")));
    assert_eq!(snapshot(&mut k, &["slots", "active/0"]), listed);
    assert_eq!(k.queued("alice", &id).unwrap()[0].n, c.value);
    assert_eq!(rec(&mut k, &id).turn, Turn::Paused { until: None });
    let intent = k.drive_begin("alice", &id).unwrap();
    assert_eq!(intent.input, "go");
    assert_eq!(
        rec(&mut k, &id).turn,
        Turn::Running {
            since: 2000,
            activity: None
        }
    );
    assert_eq!(requests(&k).len(), n0);
    assert!(k.queued("alice", &id).unwrap().is_empty());
    // paused until a time: the input waits in the queue
    let mut r = rec(&mut k, &id);
    r.turn = Turn::Paused { until: Some(9000) };
    r.save(&mut k.state).unwrap();
    let c = k.say("alice", &id, "s2", "later").unwrap();
    assert_eq!(c.value, 3);
    assert_eq!(c.pushes[0].value["entry"]["kind"], "message");
    assert_eq!(
        c.pushes[0].value["entry"]["body"]["content"][0]["text"],
        "later"
    );
    assert_eq!(
        c.pushes[1].value,
        json!({"type": "queue", "inputs": [{"n": 3, "input": "later"}]})
    );
    assert_eq!(rec(&mut k, &id).turn, Turn::Paused { until: Some(9000) });
    assert_eq!(requests(&k).len(), n0);
}

#[test]
fn ac2_drive_on_idle_with_a_full_queue_takes_the_oldest() {
    for turn in [completed(), Turn::Paused { until: None }] {
        let mut k = kernel();
        let id = started(&mut k, "alice", "k");
        for i in 0..31 {
            k.say("alice", &id, &format!("c{i}"), &format!("in{i}"))
                .unwrap();
        }
        let mut r = rec(&mut k, &id);
        r.turn = turn;
        r.save(&mut k.state).unwrap();
        assert_eq!(
            k.say("alice", &id, "new", "fresh").unwrap_err(),
            KernelError::QueueFull
        );
        let intent = k.drive_begin("alice", &id).unwrap();
        assert_eq!(intent.input, IN);
        let c = k.say("alice", &id, "new", "fresh").unwrap();
        let q = k.queued("alice", &id).unwrap();
        assert_eq!(q.len(), 32);
        assert_eq!(q[0].input, "in0");
        assert_eq!(q[31].input, "fresh");
        assert_eq!(c.value, q[31].n);
        assert!(requests(&k).is_empty());
    }
}

#[test]
fn ac3_queued_input_over_the_bytes_is_queue_full_and_writes_nothing() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.drive_begin("alice", &id).unwrap();
    k.say("alice", &id, "s", "x").unwrap();
    for i in 0..7 {
        k.say("alice", &id, &format!("b{i}"), &"x".repeat(262_144))
            .unwrap();
    }
    k.say("alice", &id, "t", &"x".repeat(262_143)).unwrap();
    let mut r = rec(&mut k, &id);
    r.turn = Turn::Paused { until: None };
    r.save(&mut k.state).unwrap();
    let n0 = requests(&k).len();
    k.state.reset_counts();
    assert_eq!(
        k.say("alice", &id, "over", &"x".repeat(262_144))
            .unwrap_err(),
        KernelError::QueueFull
    );
    assert_eq!(k.state.counts().puts + k.state.counts().deletes, 0);
    assert_eq!(requests(&k).len(), n0);
    assert_eq!(k.queued("alice", &id).unwrap().len(), 9);
    assert_eq!(rec(&mut k, &id).turn, Turn::Paused { until: None });
    // no key was kept: the same key, once there is room, does the call
    for n in 2..=9 {
        k.unqueue("alice", &id, n).unwrap();
    }
    k.say("alice", &id, "over", &"x".repeat(262_144)).unwrap();
    assert_eq!(requests(&k).len(), n0);
}

fn interrupted() -> Turn {
    Turn::Idle {
        stop: Stop::Interrupted,
        seconds: None,
        tools: None,
        tokens: None,
    }
}

fn page0(k: &mut K) -> Vec<String> {
    active::read_page(&mut k.state, 0)
        .into_iter()
        .map(|e| e.id)
        .collect()
}

#[test]
fn ac1_interrupt_without_a_replacement_ends_an_active_turn() {
    for t in [
        None,
        Some(Turn::Waiting {
            asks: vec!["a1".into()],
            expires_at: None,
        }),
        Some(Turn::Paused { until: Some(5000) }),
    ] {
        let mut k = kernel();
        let id = started(&mut k, "alice", "k");
        k.drive_begin("alice", &id).unwrap();
        super::initialized(&mut k, "t1");
        k.provider(&id, ask("a1", "ask", 0)).unwrap();
        k.say("alice", &id, "q", "later").unwrap();
        if let Some(t) = t {
            let mut r = rec(&mut k, &id);
            r.turn = t;
            r.save(&mut k.state).unwrap();
        }
        let n = entries(&mut k, "alice", &id).len();
        let sent = requests(&k).len();
        let c = k.interrupt("alice", &id, None).unwrap();
        let r = rec(&mut k, &id);
        assert_eq!(r.turn, interrupted());
        assert!(r.open.is_empty(), "direct interruption closes the ask");
        assert_eq!(r.active_page, None);
        assert!(page0(&mut k).is_empty());
        assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
        let es = entries(&mut k, "alice", &id);
        assert_eq!(es.len(), n + 2);
        assert_eq!(es[n]["kind"], "ask");
        assert_eq!(es[n]["body"]["decision"]["outcome"], "deny");
        assert_eq!(es[n + 1]["kind"], "turn");
        assert_eq!(
            es[n + 1]["body"],
            json!({"state": "idle", "stop": {"kind": "interrupted"}})
        );
        assert!(c
            .pushes
            .iter()
            .any(|p| p.value["type"] == "entry" && p.value["entry"]["kind"] == "ask"));
        assert!(c
            .pushes
            .iter()
            .any(|p| p.value["type"] == "entry" && p.value["entry"]["kind"] == "turn"));
        assert!(c
            .pushes
            .iter()
            .any(|p| p.value["type"] == "turn" && p.value["state"]["state"] == "idle"));
        assert!(
            requests(&k)[sent..].is_empty(),
            "direct interrupt does not target a host stream"
        );
    }
}

#[test]
fn ac1_interrupt_on_an_inactive_session_changes_nothing() {
    for t in [completed(), Turn::Unknown, Turn::ResumeLost] {
        let mut k = kernel();
        let id = started(&mut k, "alice", "k");
        let mut r = rec(&mut k, &id);
        r.turn = t;
        r.save(&mut k.state).unwrap();
        let before = k.state.get(&Record::key_of(&id));
        let sent = requests(&k);
        let c = k.interrupt("alice", &id, None).unwrap();
        assert!(c.pushes.is_empty());
        assert_eq!(k.state.get(&Record::key_of(&id)), before);
        assert_eq!(requests(&k), sent);
    }
}

#[test]
fn ac1_interrupt_with_a_replacement_starts_it_and_the_session_stays_active() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.drive_begin("alice", &id).unwrap();
    super::initialized(&mut k, "t1");
    k.say("alice", &id, "q", "later").unwrap();
    let sent = requests(&k).len();
    let c = k.interrupt("alice", &id, Some("instead")).unwrap();
    let r = rec(&mut k, &id);
    assert!(matches!(
        r.turn,
        Turn::Idle {
            stop: Stop::AwaitingDrive,
            ..
        }
    ));
    assert_eq!(r.active_page, None);
    assert!(page0(&mut k).is_empty());
    assert_eq!(
        k.queued("alice", &id)
            .unwrap()
            .iter()
            .map(|q| q.input.as_str())
            .collect::<Vec<_>>(),
        ["later", "instead"]
    );
    let es = entries(&mut k, "alice", &id);
    assert_eq!(es[es.len() - 3]["body"]["stop"]["kind"], "interrupted");
    assert_eq!(es[es.len() - 2]["body"]["content"][0]["text"], "instead");
    assert_eq!(es[es.len() - 1]["body"]["stop"]["kind"], "awaiting-drive");
    assert!(c.pushes.iter().any(|p| p.value["type"] == "queue"));
    assert!(requests(&k)[sent..].is_empty());
    // The existing queued input retains its place. Each replacement starts on a drive.
    let first = k.drive_begin("alice", &id).unwrap();
    assert_eq!(first.input, "later");
    assert_eq!(page0(&mut k), std::slice::from_ref(&id));
    k.drive_end("alice", &id, first.turn, DriveOutcome::Completed)
        .unwrap();
    let second = k.drive_begin("alice", &id).unwrap();
    assert_eq!(second.input, "instead");
    k.drive_end("alice", &id, second.turn, DriveOutcome::Completed)
        .unwrap();
    k.interrupt("alice", &id, Some("again")).unwrap();
    assert!(matches!(
        rec(&mut k, &id).turn,
        Turn::Idle {
            stop: Stop::AwaitingDrive,
            ..
        }
    ));
    assert!(page0(&mut k).is_empty());
    assert_eq!(k.drive_begin("alice", &id).unwrap().input, "again");
    assert_eq!(rec(&mut k, &id).active_page, Some(0));
}

#[test]
fn ac1_interrupt_refusals_write_nothing() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let big = "x".repeat(262_145);
    let before = snapshot(&mut k, &[&Record::key_of(&id), "active/0", "slots"]);
    assert_eq!(
        k.interrupt("alice", &id, Some(&big)).unwrap_err(),
        KernelError::TooLarge(262_144)
    );
    assert_eq!(
        k.interrupt("bob", &id, None).unwrap_err(),
        KernelError::NotOwner
    );
    assert_eq!(
        k.interrupt("alice", "nope", None).unwrap_err(),
        KernelError::UnknownSession("nope".into())
    );
    assert_eq!(
        snapshot(&mut k, &[&Record::key_of(&id), "active/0", "slots"]),
        before
    );
}

#[test]
fn ac2_cancel_closes_asks_ends_the_turn_and_keeps_the_queue() {
    for t in [
        None,
        Some(completed()),
        Some(Turn::Unknown),
        Some(Turn::ResumeLost),
    ] {
        let mut k = kernel();
        let id = started(&mut k, "alice", "k");
        k.drive_begin("alice", &id).unwrap();
        k.provider(&id, ask("a1", "ask", 0)).unwrap();
        k.provider(&id, ask("a2", "ask", 0)).unwrap();
        k.answer("alice", &id, "ka", "a2", r#"{"allow":true}"#)
            .unwrap();
        k.say("alice", &id, "q", "later").unwrap();
        let inactive = t.is_some();
        if let Some(t) = t {
            let mut r = rec(&mut k, &id);
            r.turn = t.clone();
            if inactive {
                r.active_page = None;
            }
            r.save(&mut k.state).unwrap();
        }
        let sent = requests(&k).len();
        k.cancel("alice", &id).unwrap();
        let r = rec(&mut k, &id);
        assert!(r.open.is_empty() && r.pending_answers.is_empty());
        let es = entries(&mut k, "alice", &id);
        let decided: Vec<&Value> = es
            .iter()
            .filter(|e| e["kind"] == "ask" && e["body"]["decision"].is_object())
            .collect();
        assert_eq!(decided.len(), 2); // AGT-F-12 every open ask denied
        assert_eq!(r.active_page, None);
        assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
        assert!(
            requests(&k)[sent..].is_empty(),
            "direct cancel does not target a host stream"
        );
        if inactive {
            assert_ne!(r.turn, interrupted());
        } else {
            assert_eq!(r.turn, interrupted());
            assert!(page0(&mut k).is_empty());
        }
    }
}

#[test]
fn ac2_cancel_is_the_owners_and_not_refused_for_access() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    assert_eq!(k.cancel("bob", &id).unwrap_err(), KernelError::NotOwner);
    k.state.delete("access/alice");
    k.cancel("alice", &id).unwrap();
}

#[test]
fn ac4_an_openai_profile_without_a_model_is_refused() {
    let mut k = kernel();
    k.state
        .put("profile/o", br#"{"backend":"openai"}"#.to_vec())
        .unwrap();
    crate::fixture_access::put(&mut k.state, "access/alice", br#"["p","o"]"#.to_vec()).unwrap();
    let before = k.state.len();
    let KernelError::Refused(rs) = k.start("alice", "k", "o", "{}", IN).unwrap_err() else {
        panic!("not refused")
    };
    assert_eq!(rs.len(), 1);
    assert_eq!(rs[0].field, "model");
    assert_eq!(k.state.len(), before);
    // A Claude profile without `model` still starts.
    k.start("alice", "k2", "p", "{}", IN).unwrap();
}

#[test]
fn ac1_interrupt_with_a_replacement_on_an_inactive_session_only_starts_the_turn() {
    for (t, resume) in [
        (completed(), false),
        (Turn::Unknown, true),
        (Turn::ResumeLost, false),
    ] {
        let mut k = kernel();
        let id = started(&mut k, "alice", "k");
        let first = k.drive_begin("alice", &id).unwrap().turn;
        k.drive_end("alice", &id, first, DriveOutcome::Completed)
            .unwrap();
        assert!(page0(&mut k).is_empty());
        let mut r = rec(&mut k, &id);
        r.turn = t;
        r.claude_uuid = resume.then(|| "model-uuid".into());
        r.save(&mut k.state).unwrap();
        let sent = requests(&k).len();
        k.interrupt("alice", &id, Some("instead")).unwrap();
        assert!(requests(&k)[sent..].is_empty());
        assert!(matches!(
            rec(&mut k, &id).turn,
            Turn::Idle {
                stop: Stop::AwaitingDrive,
                ..
            }
        ));
        assert!(page0(&mut k).is_empty());
        let intent = k.drive_begin("alice", &id).unwrap();
        assert_eq!(intent.input, "instead");
        let launch: Value = serde_json::from_str(intent.launch.as_deref().unwrap()).unwrap();
        assert_eq!(launch.get("session").is_some(), resume);
        assert!(matches!(rec(&mut k, &id).turn, Turn::Running { .. }));
        assert_eq!(page0(&mut k), std::slice::from_ref(&id));
    }
}

#[test]
fn ac1_ac2_interrupt_and_cancel_do_the_r6_step_first() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.drive_begin("alice", &id).unwrap();
    k.host.generation = 2;
    let sent = requests(&k).len();
    // R6 makes the running turn `unknown`: nothing left to interrupt.
    k.interrupt("alice", &id, None).unwrap();
    assert_eq!(rec(&mut k, &id).turn, Turn::Unknown);
    assert_eq!(requests(&k).len(), sent);

    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_claude_event("alice", &id, turn, ask("a1", "ask", 0))
        .unwrap();
    k.host.generation = 2;
    let sent = requests(&k).len();
    k.cancel("alice", &id).unwrap();
    let r = rec(&mut k, &id);
    assert_eq!(r.turn, Turn::Unknown);
    let es = entries(&mut k, "alice", &id);
    let reasons: Vec<&Value> = es
        .iter()
        .filter(|e| e["kind"] == "ask" && e["body"]["decision"].is_object())
        .map(|e| &e["body"]["decision"]["reason"])
        .collect();
    assert_eq!(reasons, [&json!("restart")]);
    // The restart step released the drive: no empty-stream host request is sent.
    assert!(requests(&k)[sent..].is_empty());
}

/// S35-fix1 AC2, AC3: an ask entry, its decision when the host resolves it and a `say`'s `turn` entry go
/// out live as `entry` items with the index `read` gives them.
#[test]
fn s35_fix1_an_ask_its_decision_and_a_say_go_out_as_entry_items() {
    let live = |c: &Called<()>| -> Vec<(String, u64)> {
        c.pushes
            .iter()
            .filter(|p| p.value["type"] == "entry")
            .map(|p| {
                let e = &p.value["entry"];
                (
                    e["kind"].as_str().unwrap().to_string(),
                    e["i"].as_u64().unwrap(),
                )
            })
            .collect()
    };
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.drive_begin("alice", &id).unwrap();
    let c = k.provider(&id, ask("a1", "ask", 9000)).unwrap();
    let es = entries(&mut k, "alice", &id);
    let i = es.iter().find(|e| e["kind"] == "ask").unwrap()["i"]
        .as_u64()
        .unwrap();
    // the ask entry, then the `waiting` turn entry
    assert_eq!(live(&c), [("ask".into(), i), ("turn".into(), i + 1)]);
    let c = k.provider(&id, resolved("a1", "expired", None)).unwrap();
    let es = entries(&mut k, "alice", &id);
    let d = es
        .iter()
        .find(|e| e["kind"] == "ask" && e["i"] != i)
        .unwrap();
    assert_eq!(d["body"]["decision"]["by"], "host");
    let got = live(&c);
    assert_eq!(got[0], ("ask".into(), d["i"].as_u64().unwrap()), "{got:?}");
    assert!(got.iter().all(|(_, n)| *n > i + 1), "{got:?}");
    // an adapter's entry that carries the decision of an open ask goes out live as well
    k.provider(&id, ask("a2", "ask", 9000)).unwrap();
    let mut decided = ask("a2", "ask", 9000);
    if let ProviderEvent::Out(Out { entry: Some(e), .. }) = &mut decided {
        e.body["decision"] = json!({"outcome": "allow", "by": "host"});
    }
    let c = k.provider(&id, decided).unwrap();
    let es = entries(&mut k, "alice", &id);
    let d = es
        .iter()
        .rfind(|e| e["kind"] == "ask" && e["body"]["decision"]["outcome"] == "allow")
        .unwrap();
    assert_eq!(live(&c)[0], ("ask".into(), d["i"].as_u64().unwrap()));
    // an idle turn: the say's user message and its `running` turn entry both are
    k.provider(&id, idle()).unwrap();
    let c = k.say("alice", &id, "k2", "x").unwrap();
    let es = entries(&mut k, "alice", &id);
    let n = es.last().unwrap()["i"].as_u64().unwrap();
    assert_eq!(es.last().unwrap()["kind"], "turn");
    assert_eq!(es[es.len() - 2]["kind"], "message");
    let got: Vec<(String, u64)> = c
        .pushes
        .iter()
        .filter(|p| p.value["type"] == "entry")
        .map(|p| {
            (
                p.value["entry"]["kind"].as_str().unwrap().to_string(),
                p.value["entry"]["i"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(got, [("message".into(), n - 1), ("turn".into(), n)]);
}

/// S35-fix1 AC1, AC2 (9.4): an entry over 256 KiB goes out live as its `part` entries, each with the
/// index `read` gives it, as replay pushes it.
#[test]
fn s35_fix1_a_large_ask_goes_out_live_as_its_parts() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let n0 = rec(&mut k, &id).meta().last;
    let mut big = ask("a1", "ask", 9000);
    if let ProviderEvent::Out(Out { entry: Some(e), .. }) = &mut big {
        e.body["input"] = json!({"file_path": "/w/a.rs", "content": "x".repeat(300 * 1024)});
    }
    let c = k.provider(&id, big).unwrap();
    let stored: Vec<Value> = k
        .read("alice", &id, n0, None, 256)
        .unwrap()
        .entries
        .iter()
        .map(|e| serde_json::from_str(e).unwrap())
        .collect();
    let live: Vec<Value> = c
        .pushes
        .iter()
        .filter(|p| p.value["type"] == "entry")
        .map(|p| p.value["entry"].clone())
        .collect();
    assert_eq!(live[0]["kind"], "part");
    assert_eq!(live, stored); // AGT-F-42 the full input reaches the owner
}
