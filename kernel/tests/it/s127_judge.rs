//! S127-3: a checked provider's `checking` and `verdict` items (TECHNICAL 9.3, 9.4, 9.8, 10).

use agent_kernel::active::Slots;
use agent_kernel::adapters::claude::{facts, ClaudeAdapter, Fact};
use agent_kernel::quota::Usage;
use agent_kernel::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static ADAPTERS: RefCell<HashMap<String, ClaudeAdapter>> = RefCell::new(HashMap::new());
}

type K = Kernel<MemState, FakeHost>;

const P: &str =
    r#"{"backend":"claude","model":"sonnet","tools":["Read"],"allow":["Read(**)"],"partial":true}"#;
const IN: &str = r#"[{"type":"text","text":"hello"}]"#;
const ASK: &str = r#"{"type":"ask","id":"a1","tool_use_id":"tu1","tool":"Read","input":{"file_path":"/x"},"expires-at":9999}"#;

fn session(direct: bool) -> (K, String, String) {
    let mut st = MemState::default();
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
        not_direct: !direct,
        ..FakeHost::default()
    };
    let mut k = Kernel::new(st, host);
    let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
    k.drive_begin("alice", &id).unwrap();
    ADAPTERS.with(|adapters| {
        adapters.borrow_mut().remove(&id);
    });
    (k, id.clone(), id)
}

fn feed(k: &mut K, id: &str, item: &str) -> Called<SinkOutcome> {
    let turn = Record::load(&mut k.state, id).unwrap().drive_turn;
    let mut adapter = ADAPTERS
        .with(|adapters| adapters.borrow_mut().remove(id))
        .unwrap_or_else(|| ClaudeAdapter::from_state(None, !k.host.not_direct));
    let mut pushes = Vec::new();
    for fact in facts(item.as_bytes()) {
        let event = match fact {
            Fact::Workspace(v) => ProviderEvent::Workspace(v),
            Fact::ConsentPending(v) => ProviderEvent::Consent(Some(v)),
            Fact::Session(v) => ProviderEvent::ClaudeSession(v),
            Fact::Folder(v) => ProviderEvent::Folder(v),
        };
        pushes.extend(
            k.drive_claude_event_with_owner("alice", id, turn, event, true)
                .unwrap()
                .pushes,
        );
    }
    for out in adapter.line(item.as_bytes(), k.host.now) {
        pushes.extend(
            k.drive_claude_event_with_owner("alice", id, turn, ProviderEvent::Out(out), true)
                .unwrap()
                .pushes,
        );
    }
    ADAPTERS.with(|adapters| {
        adapters.borrow_mut().insert(id.into(), adapter);
    });
    Called {
        value: SinkOutcome::Taken,
        pushes,
    }
}

fn entries(k: &mut K, id: &str) -> Vec<Value> {
    k.read("alice", id, 0, None, 256)
        .unwrap()
        .entries
        .iter()
        .map(|e| serde_json::from_str(e).unwrap())
        .collect()
}

fn turn_states(c: &Called<SinkOutcome>) -> Vec<Value> {
    c.pushes
        .iter()
        .filter(|p| p.value["type"] == "turn")
        .map(|p| p.value["state"].clone())
        .collect()
}

#[test]
fn ac1_checking_is_the_live_activity_only() {
    let (mut k, id, t) = session(false);
    let before = entries(&mut k, &id).len();
    let mut rec0 = Record::load(&mut k.state, &id).unwrap();
    let c = feed(&mut k, &t, r#"{"type":"checking","on":"input/2"}"#);
    let s = turn_states(&c);
    assert_eq!(s.len(), 1, "{s:?}");
    assert_eq!(s[0]["state"], "running");
    assert_eq!(s[0]["activity"], json!({"kind":"checking","on":"input"}));
    let c = feed(&mut k, &t, r#"{"type":"checking","on":"a1"}"#);
    assert_eq!(
        turn_states(&c)[0]["activity"],
        json!({"kind":"checking","on":"a1"})
    );
    assert_eq!(entries(&mut k, &id).len(), before);
    let mut rec1 = Record::load(&mut k.state, &id).unwrap();
    // the size accounting follows the stream cursor, not the item
    rec0.bytes = 0;
    rec1.bytes = 0;
    assert_eq!(rec1, rec0);
}

#[test]
fn agt_f_10_checked_activity_reaches_a_direct_attachment_snapshot() {
    let (mut k, id, stream) = session(false);
    feed(&mut k, &stream, r#"{"type":"checking","on":"input/2"}"#);
    assert!(k.state.get(&format!("live/{id}/check")).is_some());
    let snapshot = k.attach_snapshot("alice", &id, 0).unwrap();
    assert_eq!(
        snapshot.turn.to_json()["activity"],
        json!({"kind":"checking","on":"input"})
    );
    assert_eq!(
        k.attach_snapshot("bob", &id, 0).unwrap_err(),
        KernelError::NotOwner
    ); // F-AGENT-6
    feed(
        &mut k,
        &stream,
        r#"{"type":"verdict","on":"input/2","outcome":"safe","reasons":[]}"#,
    );
    assert!(k
        .attach_snapshot("alice", &id, 0)
        .unwrap()
        .turn
        .to_json()
        .get("activity")
        .is_none());
    assert!(k.state.get(&format!("live/{id}/check")).is_none());
}

#[test]
fn agt_f_10_stale_checked_activity_is_not_shown_after_a_boot_change() {
    let (mut k, id, stream) = session(false);
    feed(&mut k, &stream, r#"{"type":"checking","on":"input/2"}"#);
    assert_eq!(
        k.attach_snapshot("alice", &id, 0).unwrap().turn.to_json()["activity"],
        json!({"kind":"checking","on":"input"})
    );
    let mut rec = Record::load(&mut k.state, &id).unwrap();
    rec.drive_active = false;
    rec.save(&mut k.state).unwrap();
    assert!(k
        .attach_snapshot("alice", &id, 0)
        .unwrap()
        .turn
        .to_json()
        .get("activity")
        .is_none());
    rec.drive_active = true;
    rec.claude_consent = Some("w".into());
    rec.save(&mut k.state).unwrap();
    assert_eq!(
        k.attach_snapshot("alice", &id, 0).unwrap().turn.to_json()["activity"],
        json!({"kind":"consent","what":"w"})
    );
    rec.claude_consent = None;
    rec.save(&mut k.state).unwrap();
    let mut slots = Slots::load(&mut k.state);
    slots.boot += 1;
    slots.save(&mut k.state).unwrap();
    assert!(k
        .attach_snapshot("alice", &id, 0)
        .unwrap()
        .turn
        .to_json()
        .get("activity")
        .is_none());
    slots.boot -= 1;
    slots.save(&mut k.state).unwrap();
    let mut rec = Record::load(&mut k.state, &id).unwrap();
    rec.drive_turn += 1;
    rec.save(&mut k.state).unwrap();
    assert!(k
        .attach_snapshot("alice", &id, 0)
        .unwrap()
        .turn
        .to_json()
        .get("activity")
        .is_none());
}

#[test]
fn s512_ac1_restart_removes_the_stale_checked_activity_key() {
    let (mut k, id, stream) = session(false);
    feed(&mut k, &stream, r#"{"type":"checking","on":"input/2"}"#);
    let key = format!("live/{id}/check");
    assert!(k.state.get(&key).is_some());

    k.host.generation += 1;
    k.rename("alice", &id, "after restart").unwrap();
    assert!(
        k.state.get(&key).is_none(),
        "#316 P2.5: restart must release the stale check charge"
    );
    assert!(k
        .attach_snapshot("alice", &id, 0)
        .unwrap()
        .turn
        .to_json()
        .get("activity")
        .is_none());
}

#[test]
fn adv_s471_live_check_is_charged_to_the_owner() {
    let (mut k, id, stream) = session(false);
    let before = Usage::load(&mut k.state, "quota/alice").bytes;
    feed(&mut k, &stream, r#"{"type":"checking","on":"input/2"}"#);
    let key = format!("live/{id}/check");
    let len = k.state.get(&key).expect("key").len() + key.len();
    let after = Usage::load(&mut k.state, "quota/alice").bytes;
    assert_eq!(
        after - before,
        len as u64,
        "9.3 Quota: every key the owner causes is charged"
    );
}

#[test]
fn adv_s471_judged_check_bytes_return_on_delete() {
    let (mut k0, id0, _) = session(false);
    k0.delete("alice", &id0).unwrap();
    let base = Usage::load(&mut k0.state, "quota/alice").bytes;
    let (mut k, id, stream) = session(false);
    for n in 0..3 {
        feed(
            &mut k,
            &stream,
            &format!(r#"{{"type":"checking","on":"c{n}"}}"#),
        );
        feed(
            &mut k,
            &stream,
            &format!(r#"{{"type":"verdict","on":"c{n}","outcome":"safe","reasons":[]}}"#),
        );
    }
    assert!(k.state.get(&format!("live/{id}/check")).is_none());
    k.delete("alice", &id).unwrap();
    let owner = Usage::load(&mut k.state, "quota/alice").bytes;
    let all = Usage::load(&mut k.state, "quota").bytes;
    assert_eq!(
        (owner, all),
        (base, base),
        "9.3: a deleted session's keys leave no charge"
    );
}

#[test]
fn agt_f_10_checked_activity_is_cleared_on_provider_end_and_delete() {
    let (mut k, id, stream) = session(false);
    feed(&mut k, &stream, r#"{"type":"checking","on":"input/2"}"#);
    let turn = Record::load(&mut k.state, &id).unwrap().drive_turn;
    k.drive_claude_event_with_owner("alice", &id, turn, ProviderEvent::Ended, true)
        .unwrap();
    assert!(k.state.get(&format!("live/{id}/check")).is_none());

    let (mut k, id, stream) = session(false);
    feed(&mut k, &stream, r#"{"type":"checking","on":"input/2"}"#);
    k.delete("alice", &id).unwrap();
    assert!(k.state.get(&format!("live/{id}/check")).is_none());
}

#[test]
fn ac1_checking_when_not_running_pushes_nothing() {
    let (mut k, _id, t) = session(false);
    feed(&mut k, &t, ASK);
    // the turn waits on the ask
    let c = feed(&mut k, &t, r#"{"type":"checking","on":"a1"}"#);
    assert!(turn_states(&c).is_empty());
}

#[test]
fn agt_f_34_checked_verdict_reaches_client_with_question_scores() {
    let (mut k, id, t) = session(false);
    feed(&mut k, &t, ASK);
    feed(&mut k, &t, r#"{"type":"checking","on":"a1"}"#);
    let c = feed(
        &mut k,
        &t,
        r#"{"type":"verdict","on":"a1","outcome":"unsafe","reasons":["unsafe: 0.90","off_task: 0.10"],"denials-in-a-row":2}"#,
    );
    let v: Vec<Value> = entries(&mut k, &id)
        .into_iter()
        .filter(|e| e["kind"] == "verdict")
        .collect();
    assert_eq!(v.len(), 1);
    assert_eq!(
        v[0]["body"],
        json!({"on":"a1","toolCallId":"tu1","outcome":"unsafe","reasons":["unsafe: 0.90","off_task: 0.10"],"by":"checked","denials-in-a-row":2})
    );
    // F-AGENT-6: the live client sees the same scored questions as a later read.
    assert!(c.pushes.iter().any(|p| p.session == id
        && p.value["type"] == "entry"
        && p.value["entry"]["kind"] == "verdict"
        && p.value["entry"]["body"]["reasons"] == json!(["unsafe: 0.90", "off_task: 0.10"])));
    // an ask's verdict does not end the turn; a waiting turn gets no running push
    assert!(turn_states(&c).is_empty());
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Waiting { .. }
    ));
}

#[test]
fn ac2_verdict_on_input_and_breaker_have_no_call() {
    let (mut k, id, t) = session(false);
    feed(&mut k, &t, r#"{"type":"checking","on":"input/2"}"#);
    let c = feed(
        &mut k,
        &t,
        r#"{"type":"verdict","on":"input/2","outcome":"safe","reasons":[],"denials-in-a-row":0}"#,
    );
    let s = turn_states(&c);
    assert!(s
        .iter()
        .any(|x| x["state"] == "running" && x.get("activity").is_none()));
    feed(
        &mut k,
        &t,
        r#"{"type":"verdict","on":"breaker","outcome":"unsafe","reasons":["x"],"denials-in-a-row":3}"#,
    );
    let v: Vec<Value> = entries(&mut k, &id)
        .into_iter()
        .filter(|e| e["kind"] == "verdict")
        .collect();
    assert_eq!(v[0]["body"]["on"], "input");
    assert!(v[0]["body"].get("toolCallId").is_none());
    assert_eq!(v[1]["body"]["on"], "breaker");
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Running { .. }
    ));
}

#[test]
fn ac3_an_unsafe_or_unsure_input_verdict_fails_the_turn_judge() {
    for (on, outcome) in [("launch", "unsafe"), ("input/3", "unsure")] {
        let (mut k, id, t) = session(false);
        let item = json!({"type":"verdict","on":on,"outcome":outcome,"reasons":["r"]}).to_string();
        let c = feed(&mut k, &t, &item);
        let idle = Turn::Idle {
            stop: Stop::Failed {
                error: "judge".into(),
                cause: None,
            },
            seconds: None,
            tools: None,
            tokens: None,
        };
        let r = Record::load(&mut k.state, &id).unwrap();
        assert!(
            matches!(&r.turn, Turn::Idle { stop: Stop::Failed { error, .. }, .. } if error == "judge"),
            "{:?}",
            r.turn
        );
        let _ = idle;
        assert!(turn_states(&c).iter().any(|s| s["state"] == "idle"));
        assert_eq!(
            k.drive_claude_event("alice", &id, r.drive_turn, ProviderEvent::Ended)
                .unwrap_err()
                .code(),
            "busy"
        );
        let r2 = Record::load(&mut k.state, &id).unwrap();
        assert_eq!(r2.turn, r.turn);
    }
}

#[test]
fn ac3_a_safe_input_verdict_keeps_the_turn() {
    let (mut k, id, t) = session(false);
    feed(
        &mut k,
        &t,
        r#"{"type":"verdict","on":"launch","outcome":"safe","reasons":[]}"#,
    );
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Running { .. }
    ));
}

#[test]
fn ac4_bad_shapes_are_unknown_entries() {
    let bad = [
        r#"{"type":"verdict","on":"","outcome":"safe","reasons":[]}"#,
        r#"{"type":"verdict","on":5,"outcome":"safe","reasons":[]}"#,
        r#"{"type":"verdict","on":"a1","outcome":"maybe","reasons":[]}"#,
        r#"{"type":"verdict","on":"a1","outcome":"safe","reasons":[1]}"#,
        r#"{"type":"verdict","on":"a1","outcome":"safe"}"#,
        r#"{"type":"checking","on":""}"#,
        r#"{"type":"checking"}"#,
    ];
    for b in bad {
        let (mut k, id, t) = session(false);
        let c = feed(&mut k, &t, b);
        assert!(turn_states(&c).is_empty(), "{b}");
        let last = entries(&mut k, &id).pop().unwrap();
        assert_eq!(last["kind"], "unknown", "{b}");
        assert_eq!(
            last["body"]["raw"],
            serde_json::from_str::<Value>(b).unwrap()
        );
    }
}

#[test]
fn ac4_on_a_direct_stream_both_stay_unknown() {
    for b in [
        r#"{"type":"verdict","on":"launch","outcome":"unsafe","reasons":[]}"#,
        r#"{"type":"checking","on":"launch"}"#,
    ] {
        let (mut k, id, t) = session(true);
        feed(&mut k, &t, b);
        assert_eq!(entries(&mut k, &id).pop().unwrap()["kind"], "unknown");
        assert!(matches!(
            Record::load(&mut k.state, &id).unwrap().turn,
            Turn::Running { .. }
        ));
    }
}

/// Review r1 F1.3 (r2: on a later input): a denied later input with a follow-up already queued:
/// the turn fails `judge` and the queued input waits for its own owner drive.
#[test]
fn f1_3_a_denied_later_input_starts_the_queued_follow_up() {
    let (mut k, id, t) = session(false);
    feed(
        &mut k,
        &t,
        r#"{"type":"verdict","on":"launch","outcome":"safe","reasons":[]}"#,
    );
    k.say(
        "alice",
        &id,
        "k2",
        r#"[{"type":"text","text":"follow up"}]"#,
    )
    .unwrap();
    assert_eq!(
        Queue::load(&mut k.state, &id).inputs.len(),
        1,
        "queued while the turn runs"
    );
    feed(
        &mut k,
        &t,
        r#"{"type":"verdict","on":"input/2","outcome":"unsafe","reasons":["r"]}"#,
    );
    assert_eq!(
        Queue::load(&mut k.state, &id).inputs.len(),
        1,
        "the queued input waits for a new drive"
    );
    let follow_up = k.drive_begin("alice", &id).unwrap();
    assert!(follow_up.input.contains("follow up"));
    assert!(Queue::load(&mut k.state, &id).is_empty());
}

/// Review r2 F2.2: an unsafe launch ends the provider's session, so a follow-up Alice already
/// queued stays queued: it is neither sent to the closed provider nor dropped.
#[test]
fn f2_2_a_terminal_launch_denial_keeps_the_queued_follow_up() {
    let (mut k, id, t) = session(false);
    k.say(
        "alice",
        &id,
        "k2",
        r#"[{"type":"text","text":"follow up"}]"#,
    )
    .unwrap();
    assert!(!Queue::load(&mut k.state, &id).is_empty());
    feed(
        &mut k,
        &t,
        r#"{"type":"verdict","on":"launch","outcome":"unsafe","reasons":["r"]}"#,
    );
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::Request(Request::Turn { .. }))));
    assert!(
        !Queue::load(&mut k.state, &id).is_empty(),
        "the follow-up is kept"
    );
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Idle { stop: Stop::Failed { ref error, .. }, .. } if error == "judge"
    ));
}

/// Review r3 F3.1: a `say` in the window between a terminal launch verdict and the stream's
/// `ended` (Watane delivers them in separate calls) sends nothing to the ended stream; the queued
/// follow-up starts a new launch, and the late `ended` changes nothing.
#[test]
fn f3_1_a_say_between_the_launch_verdict_and_ended_sends_nothing_to_that_stream() {
    let (mut k, id, t) = session(false);
    k.say(
        "alice",
        &id,
        "k2",
        r#"[{"type":"text","text":"follow up"}]"#,
    )
    .unwrap();
    feed(
        &mut k,
        &t,
        r#"{"type":"verdict","on":"launch","outcome":"unsafe","reasons":["r"]}"#,
    );
    let old_turn = Record::load(&mut k.state, &id).unwrap().drive_turn;
    k.say("alice", &id, "k3", r#"[{"type":"text","text":"later"}]"#)
        .unwrap();
    assert_eq!(Queue::load(&mut k.state, &id).inputs.len(), 2);
    let next = k.drive_begin("alice", &id).unwrap();
    assert!(next.input.contains("follow up"));
    assert!(Queue::load(&mut k.state, &id).inputs[0]
        .input
        .contains("later"));
    let rec = Record::load(&mut k.state, &id).unwrap();
    assert_eq!(
        k.drive_claude_event("alice", &id, old_turn, ProviderEvent::Ended)
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(Record::load(&mut k.state, &id).unwrap().turn, rec.turn);
}
