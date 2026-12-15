//! S40-3: the OpenAI loop (TECHNICAL 9.5): requests through `https-stream`, the reply, errors,
//! pauses, slots, interrupt, restart.

use agent_kernel::active::Slots;
use agent_kernel::openai::answer::backoff_ms;
use agent_kernel::*;
use serde_json::{json, Value};

type K = Kernel<MemState, FakeHost>;

const P: &str =
    r#"{"backend":"openai","model":"gpt-5","system-prompt":{"replace":"You are Alice's helper."}}"#;
const IN: &str = r#"[{"type":"text","text":"hi"}]"#;
const URL: &str = "https://api.openai.com/v1/responses";

fn kernel() -> K {
    let mut st = MemState::new();
    st.put("profile/o", P.as_bytes().to_vec()).unwrap();
    for who in ["alice", "bob"] {
        crate::fixture_access::put(&mut st, &format!("access/{who}"), br#"["o"]"#.to_vec())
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
        now: 1_000_000,
        ..FakeHost::default()
    };
    Kernel::new(st, host)
}

fn starts(k: &K) -> Vec<Value> {
    k.host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::HttpsStart { request } => Some(serde_json::from_str(request).unwrap()),
            _ => None,
        })
        .collect()
}

fn body_of(req: &Value) -> Value {
    serde_json::from_str(req["body"].as_str().unwrap()).unwrap()
}

fn rec(k: &mut K, id: &str) -> Record {
    Record::load(&mut k.state, id).unwrap()
}

fn lp(k: &mut K, id: &str) -> Value {
    serde_json::from_slice(&k.state.get(&format!("loop/{id}")).unwrap()).unwrap()
}

fn slots(k: &mut K) -> Slots {
    Slots::load(&mut k.state)
}

fn head(status: u16, ct: &str) -> Vec<u8> {
    json!({"status": status, "headers": {"content-type": ct}})
        .to_string()
        .into_bytes()
}

fn sse_head() -> Vec<u8> {
    head(200, "text/event-stream")
}

fn delta(t: &str) -> Vec<u8> {
    json!({"type":"response.output_text.delta","item_id":"m","output_index":0,"content_index":0,"delta":t})
        .to_string()
        .into_bytes()
}

fn message(t: &str) -> Value {
    json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":t}]})
}

fn item_done(item: &Value) -> Vec<u8> {
    json!({"type":"response.output_item.done","output_index":0,"item":item})
        .to_string()
        .into_bytes()
}

fn completed(i: u64, o: u64, output: &[Value]) -> Vec<u8> {
    json!({"type":"response.completed","response":{"id":"r","usage":{"input_tokens":i,"output_tokens":o},"output":output}})
        .to_string()
        .into_bytes()
}

fn drive_feed(k: &mut K, id: &str, turn: u64, items: Vec<Vec<u8>>) -> Vec<Push> {
    let mut pushes = Vec::new();
    for (i, item) in items.into_iter().enumerate() {
        let next = if i == 0 {
            let h: Value = serde_json::from_slice(&item).unwrap();
            k.drive_openai_head(
                "alice",
                id,
                turn,
                h["status"].as_u64().unwrap() as u16,
                h["headers"]["content-type"].as_str().unwrap(),
            )
            .unwrap()
        } else {
            k.drive_openai_event("alice", id, turn, &item).unwrap()
        };
        pushes.extend(next.pushes);
    }
    pushes
}

#[test]
fn ac1_driven_request_is_durable_and_single_claim() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let intent = k.drive_begin("alice", &id).unwrap();
    assert!(intent.request.as_ref().unwrap().contains("api.openai.com"));
    assert_eq!(lp(&mut k, &id)["state"], "driving");
    assert_eq!(lp(&mut k, &id)["turn"], 1);
    assert_eq!(lp(&mut k, &id)["next"], 1);
    assert_eq!(k.drive_begin("alice", &id).unwrap_err().code(), "busy");
    assert!(starts(&k).is_empty());
}

#[test]
fn ac2_driven_progress_head_and_completed_event_end_once() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_progress("alice", &id, turn, "openai")
        .unwrap();
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    let next = k
        .drive_openai_event("alice", &id, turn, &completed(1, 2, &[message("hello")]))
        .unwrap();
    assert_eq!(next.value, Some(agent_kernel::openai::OpenAiNext::Done));
    assert_eq!(
        k.drive_openai_end("alice", &id, turn, None)
            .unwrap_err()
            .code(),
        "busy"
    );
    assert!(matches!(
        rec(&mut k, &id).turn,
        Turn::Idle {
            stop: Stop::Completed,
            ..
        }
    ));
    assert_eq!(lp(&mut k, &id)["steps"], 1);
}

#[test]
fn ac3_driven_retry_and_usage_pause_are_named() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, turn, 503, "application/json")
        .unwrap();
    let next = k.drive_openai_end("alice", &id, turn, None).unwrap();
    let Some(agent_kernel::openai::OpenAiNext::WaitUntil(at)) = next.value else {
        panic!("expected backoff")
    };
    k.host.now = at;
    let resumed = k.drive_openai_end("alice", &id, turn, None).unwrap();
    assert!(matches!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    assert!(starts(&k).is_empty());
}

#[test]
fn ac3_driven_usage_limit_waits_for_reset_without_a_new_host_start() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, turn, 429, "application/json")
        .unwrap();
    let body = br#"{"error":{"code":"usage_limit_reached","resets_in_seconds":60}}"#;
    k.drive_openai_event("alice", &id, turn, body).unwrap();
    let next = k.drive_openai_end("alice", &id, turn, None).unwrap();
    assert_eq!(
        next.value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(1_060_000))
    );
    assert_eq!(
        rec(&mut k, &id).turn,
        Turn::Paused {
            until: Some(1_060_000)
        }
    );
    assert!(starts(&k).is_empty());
}

#[test]
fn review_f1_deadline_counts_working_time_across_usage_pause() {
    let mut k = kernel();
    k.limits.turn_deadline_ms = 10_000;
    let id = k
        .start("alice", "working-time", "o", "{}", IN)
        .unwrap()
        .value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.host.now += 3_000;
    k.drive_openai_head("alice", &id, turn, 429, "application/json")
        .unwrap();
    k.drive_openai_event("alice", &id, turn, &usage_limit_body(60))
        .unwrap();
    let paused = k.drive_openai_end("alice", &id, turn, None).unwrap();
    assert_eq!(
        paused.value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(1_063_000))
    );
    k.host.now = 1_063_000;
    let resumed = k.drive_openai_end("alice", &id, turn, None).unwrap();
    assert!(matches!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    assert!(rec(&mut k, &id)
        .deadlines
        .iter()
        .any(|d| d.what == "turn-deadline" && d.at == 1_070_000));
    assert!(matches!(
        k.drive_checkpoint("alice", &id, turn).unwrap(),
        DrivePermit::Continue { .. }
    ));
    k.host.now = 1_070_000;
    assert!(matches!(
        k.drive_checkpoint("alice", &id, turn).unwrap(),
        DrivePermit::Stopped(Stop::Stopped { limit }) if limit == "turn-deadline"
    ));
}

#[test]
fn ac3_driven_cancel_releases_request_and_rejects_late_response() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    assert_eq!(slots(&mut k).request, 1);
    k.cancel("alice", &id).unwrap();
    assert_eq!(slots(&mut k).request, 0);
    assert_eq!(
        k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
            .unwrap_err()
            .code(),
        "busy"
    );
    assert!(starts(&k).is_empty());
}

#[test]
fn ac2_driven_bare_close_fails_once() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    let next = k.drive_openai_end("alice", &id, turn, None).unwrap();
    assert_eq!(next.value, Some(agent_kernel::openai::OpenAiNext::Done));
    assert!(matches!(
        rec(&mut k, &id).turn,
        Turn::Idle {
            stop: Stop::Failed { .. },
            ..
        }
    ));
    assert_eq!(
        k.drive_openai_end("alice", &id, turn, None)
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(slots(&mut k).request, 0);
}

fn call(id: &str) -> Value {
    json!({"type":"function_call","id":"fc","call_id":id,"name":"tool","arguments":"{}"})
}

fn turn(k: &mut K, id: &str) -> Turn {
    rec(k, id).turn
}

fn idle(stop: Stop, tokens: Option<u64>) -> Turn {
    Turn::Idle {
        stop,
        seconds: Some(0),
        tools: None,
        tokens,
    }
}

fn started(k: &mut K, owner: &str, key: &str) -> String {
    k.start(owner, key, "o", "{}", IN).unwrap().value
}

/// A session whose first request is answered `text` and has ended.
fn answered(k: &mut K, owner: &str, key: &str, text: &str) -> String {
    let id = started(k, owner, key);
    let turn = k.drive_begin(owner, &id).unwrap().turn;
    let pushes = drive_feed(
        k,
        &id,
        turn,
        vec![
            sse_head(),
            item_done(&message(text)),
            completed(10, 5, &[message(text)]),
        ],
    );
    assert!(pushes
        .iter()
        .any(|p| p.value["type"] == "turn" && p.value["state"]["state"] == "idle"));
    id
}

fn timer_after(k: &K, id: &str) -> Vec<u64> {
    k.host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::TimerAfter { id: i, delay_ms } if i == id => Some(*delay_ms),
            _ => None,
        })
        .collect()
}

#[test]
fn ac1_drive_begin_commits_one_request_and_no_provider() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    assert!(starts(&k).is_empty());
    let intent = k.drive_begin("alice", &id).unwrap();
    let req: Value = serde_json::from_str(intent.request.as_deref().unwrap()).unwrap();
    let keys: Vec<&str> = req
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        ["account", "body", "headers", "idle-s", "method", "url"]
    );
    assert_eq!(req["url"], URL);
    assert_eq!(req["method"], "POST");
    assert_eq!(
        req["headers"],
        json!({"content-type":"application/json","accept":"text/event-stream"})
    );
    assert_eq!(req["account"], "openai");
    assert_eq!(req["idle-s"], 90);
    let b = body_of(&req);
    assert_eq!(b["model"], "gpt-5");
    assert_eq!(b["instructions"], "You are Alice's helper.");
    assert_eq!(
        b["input"],
        json!([{"type":"message","role":"user","content":[{"type":"input_text","text":"hi"}]}])
    );
    assert_eq!(b["store"], false);
    assert_eq!(b["stream"], true);
    assert_eq!(b["prompt_cache_key"], id.as_str());
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::StartProvider { .. })));
    assert_eq!(intent.session, id);
    assert_eq!(intent.turn, 1);
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
    assert_eq!(slots(&mut k).request, 1);
    assert_eq!(lp(&mut k, &id)["state"], "driving");
    assert!(rec(&mut k, &id).streams.is_empty());
    assert!(starts(&k).is_empty());
}

#[test]
fn s424_11_deadline_checkpoint_stops_the_claim_before_late_response() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "deadline");
    let started_at = k.host.now;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    let DrivePermit::Continue {
        deadline_at: Some(at),
    } = k.drive_checkpoint("alice", &id, claim).unwrap()
    else {
        panic!("expected deadline")
    };
    assert_eq!(at, started_at + 1_800_000);
    k.host.now = at;
    assert_eq!(
        k.drive_checkpoint("alice", &id, claim).unwrap(),
        DrivePermit::Stopped(Stop::Stopped {
            limit: "turn-deadline".into()
        })
    );
    assert_eq!(
        k.drive_openai_event("alice", &id, claim, &completed(1, 1, &[]))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(
        k.drive_checkpoint("alice", &id, claim).unwrap(),
        DrivePermit::Stopped(Stop::Stopped {
            limit: "turn-deadline".into()
        })
    );
    let stops = k
        .read("alice", &id, 0, None, 100)
        .unwrap()
        .entries
        .into_iter()
        .filter(|line| {
            let entry: Value = serde_json::from_str(line).unwrap();
            entry["kind"] == "turn" && entry["body"]["stop"]["limit"] == "turn-deadline"
        })
        .count();
    assert_eq!(stops, 1);
}

#[test]
fn s424_11_deadline_override_and_stop_keep_the_next_input_queued() {
    let mut k = kernel();
    k.limits.turn_deadline_ms = 25;
    let id = started(&mut k, "alice", "stop-queued");
    let started_at = k.host.now;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    assert_eq!(
        k.drive_checkpoint("alice", &id, claim).unwrap(),
        DrivePermit::Continue {
            deadline_at: Some(started_at + 25)
        }
    );
    assert_eq!(timer_after(&k, &format!("s/{id}")).last(), Some(&25));
    k.say("alice", &id, "next", IN).unwrap();
    k.drive_end("alice", &id, claim, DriveOutcome::Interrupted)
        .unwrap();
    assert_eq!(
        k.drive_openai_event("alice", &id, claim, &completed(1, 1, &[]))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert!(matches!(
        rec(&mut k, &id).turn,
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
    assert!(rec(&mut k, &id)
        .deadlines
        .iter()
        .all(|d| d.what != "turn-deadline"));
    assert_eq!(k.drive_begin("alice", &id).unwrap().turn, claim + 1);
}

#[test]
fn s424_11_timer_stops_due_turn_without_starting_later_work() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "timer-deadline");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    let DrivePermit::Continue {
        deadline_at: Some(at),
    } = k.drive_checkpoint("alice", &id, claim).unwrap()
    else {
        panic!("expected deadline")
    };
    k.host.now = at;
    k.host.firing_origin = Some("alice".into());
    k.host.calls.clear();
    k.timer(&format!("s/{id}"));
    assert!(
        matches!(rec(&mut k, &id).turn, Turn::Idle { stop: Stop::Stopped { ref limit }, .. } if limit == "turn-deadline") // AGT-F-36 OpenAI turn deadline names the limit
    );
    assert_eq!(
        k.drive_checkpoint("alice", &id, claim).unwrap(),
        DrivePermit::Stopped(Stop::Stopped {
            limit: "turn-deadline".into()
        })
    );
    assert!(starts(&k).is_empty());
    assert!(k
        .drive_openai_event("alice", &id, claim, &completed(1, 1, &[]))
        .is_err());
}

#[test]
fn s424_11_driven_step_cap_aborts_call_then_stops_after_one_summary() {
    let mut k = kernel();
    let mut profile: Value = serde_json::from_str(P).unwrap();
    profile["max-turns"] = json!(1);
    k.state
        .put("profile/o", profile.to_string().into_bytes())
        .unwrap();
    crate::fixture_access::put(&mut k.state, "access/alice", br#"["o"]"#.to_vec()).unwrap();
    let id = started(&mut k, "alice", "step-cap");
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    let call = json!({"type":"function_call","id":"fc","call_id":"c1","name":"f","arguments":"{}"});
    let next = k
        .drive_openai_event("alice", &id, turn, &completed(1, 1, &[call]))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = next.value else {
        panic!("expected summary request")
    };
    let body: Value = body_of(&serde_json::from_str::<Value>(&request).unwrap());
    assert!(body.get("tools").is_none());
    assert!(body.to_string().contains("aborted"));
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("alice", &id, turn, &completed(1, 1, &[message("summary")]))
        .unwrap();
    assert!(
        matches!(rec(&mut k, &id).turn, Turn::Idle { stop: Stop::Stopped { ref limit }, .. } if limit == "model-steps")
    );
}

#[test]
fn s424_11_token_cap_precedes_the_model_step_summary() {
    let mut k = kernel();
    let mut profile: Value = serde_json::from_str(P).unwrap();
    profile["max-turns"] = json!(1);
    profile["max-tokens"] = json!(1);
    k.state
        .put("profile/o", profile.to_string().into_bytes())
        .unwrap();
    crate::fixture_access::put(&mut k.state, "access/alice", br#"["o"]"#.to_vec()).unwrap();
    let id = started(&mut k, "alice", "token-before-summary");
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    let call = json!({"type":"function_call","id":"fc","call_id":"c1","name":"f","arguments":"{}"});
    let next = k
        .drive_openai_event("alice", &id, turn, &completed(1, 1, &[call]))
        .unwrap();
    assert_eq!(next.value, Some(agent_kernel::openai::OpenAiNext::Done));
    assert!(
        matches!(rec(&mut k, &id).turn, Turn::Idle { stop: Stop::Stopped { ref limit }, .. } if limit == "max-tokens")
    );
}

#[test]
fn ac1_a_host_transport_error_does_not_run_during_prepare() {
    let mut k = kernel();
    k.host.https_error = Some("destination".into());
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let intent = k.drive_begin("alice", &id).unwrap();
    assert!(intent.request.is_some());
    let next = k
        .drive_openai_end("alice", &id, intent.turn, Some("destination"))
        .unwrap();
    assert_eq!(next.value, Some(agent_kernel::openai::OpenAiNext::Done));
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Idle {
            stop: Stop::Failed { .. },
            ..
        }
    ));
    assert!(starts(&k).is_empty());
}

#[test]
fn ac2_the_reply_streams_is_stored_and_ends_the_turn() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.attach("alice", &id, 0).unwrap();
    let intent = k.drive_begin("alice", &id).unwrap();
    assert!(intent.request.is_some());
    k.host.calls.clear();
    let reply = message("hello");
    let pushes = drive_feed(
        &mut k,
        &id,
        intent.turn,
        vec![
            sse_head(),
            delta("hel"),
            delta("lo"),
            item_done(&reply),
            completed(
                123,
                7,
                &[
                    json!({"type":"reasoning","id":"rs","encrypted_content":"e"}),
                    reply.clone(),
                ],
            ),
        ],
    );
    assert!(!pushes.is_empty());
    // The deltas, the whole message and the usage reached the owner stream.
    let pushed: Vec<Value> = k
        .host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::Push { value, .. } => Some(value.clone()),
            _ => None,
        })
        .collect();
    let chunks: Vec<&Value> = pushed
        .iter()
        .filter(|v| v["sessionUpdate"] == "agent_message_chunk")
        .collect();
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0]["content"]["text"], "hel");
    assert_eq!(chunks[2]["content"]["text"], "hello");
    assert!(chunks[2]["_meta"]["watane"]["i"].is_u64());
    assert!(pushed.iter().any(|v| v["_meta"]["watane"]
        == json!({"type":"usage","context-used":123,"context-window":272000,"compact-at":200000}))); // AGT-F-44 context use and the summarising threshold after each step
    assert_eq!(
        turn(&mut k, &id),
        idle(Stop::Completed, Some(130)),
        "tokens are the turn's input and output"
    );
    // The entry is stored, and the response's output is in the wire.
    let page = k.read("alice", &id, 0, None, 20).unwrap();
    assert!(page
        .entries
        .iter()
        .any(|l| l.contains(r#""kind":"message""#) && l.contains("hello")));
    let l = lp(&mut k, &id);
    assert_eq!(l["state"], "idle");
    assert_eq!(l["steps"], 1);
    assert_eq!(l["next"], 3);
    // Completion frees the slot inside the drive transition.
    assert_eq!(slots(&mut k).request, 0);
    assert_eq!(
        rec(&mut k, &id).streams.len(),
        1,
        "only the attached owner stream remains"
    );
    assert_eq!(
        k.drive_openai_end("alice", &id, intent.turn, None)
            .unwrap_err()
            .code(),
        "busy"
    );
}

#[test]
fn ac2b_consent_pending_shows_until_the_head_and_a_refusal_fails_the_turn() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.attach("alice", &id, 0).unwrap();
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.host.calls.clear();
    let c = k
        .drive_openai_progress("alice", &id, claim, "openai")
        .unwrap();
    assert!(c
        .pushes
        .iter()
        .any(|p| p.value["state"]["activity"] == json!({"kind":"consent","what":"openai"})));
    // An attach during the wait shows it.
    let a = k.attach("alice", &id, 0).unwrap();
    let Attached::Live { .. } = a.value else {
        panic!("not live")
    };
    let shown = k.host.calls.iter().any(|c| match c {
        HostCall::Push { value, .. } => {
            value["_meta"]["watane"]["state"]["activity"]
                == json!({"kind":"consent","what":"openai"})
        }
        _ => false,
    });
    assert!(shown);
    let c = k
        .drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    assert!(c
        .pushes
        .iter()
        .any(|p| p.value["type"] == "turn" && p.value["state"].get("activity").is_none()));
    // A second request, refused by the participant.
    let id2 = started(&mut k, "bob", "k2");
    let claim2 = k.drive_begin("bob", &id2).unwrap().turn;
    k.drive_openai_progress("bob", &id2, claim2, "openai")
        .unwrap();
    k.drive_openai_end("bob", &id2, claim2, Some("consent-refused(openai)"))
        .unwrap();
    assert_eq!(
        turn(&mut k, &id2),
        idle(
            Stop::Failed {
                error: "consent-refused(openai)".into(), // F-AGENT-5 the participant's consent gates use of the plan
                cause: None
            },
            None
        )
    );
}

#[test]
fn ac3_a_second_request_extends_the_first_and_keeps_its_instructions() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let first = k.drive_begin("alice", &id).unwrap();
    let a = body_of(&serde_json::from_str::<Value>(first.request.as_deref().unwrap()).unwrap());
    drive_feed(
        &mut k,
        &id,
        first.turn,
        vec![sse_head(), completed(10, 5, &[message("hello")])],
    );
    k.say("alice", &id, "k2", r#"[{"type":"text","text":"more"}]"#)
        .unwrap();
    assert!(starts(&k).is_empty());
    let second = k.drive_begin("alice", &id).unwrap();
    let b = body_of(&serde_json::from_str::<Value>(second.request.as_deref().unwrap()).unwrap());
    assert_eq!(a["instructions"], b["instructions"]);
    let (ia, ib) = (
        a["input"].as_array().unwrap(),
        b["input"].as_array().unwrap(),
    );
    assert_eq!(ia.len(), 1);
    assert_eq!(ib.len(), 3);
    assert_eq!(&ib[..1], &ia[..]);
    assert_eq!(ib[1]["role"], "assistant");
    assert_eq!(ib[2]["content"][0]["text"], "more");
    assert_eq!(lp(&mut k, &id)["instructions"], "You are Alice's helper.");
}

#[test]
fn ac3_an_overlay_appends_to_the_instructions_once() {
    let mut k = kernel();
    let id = k
        .start(
            "alice",
            "k",
            "o",
            r#"{"system-prompt-append":"Be brief."}"#,
            IN,
        )
        .unwrap()
        .value;
    let intent = k.drive_begin("alice", &id).unwrap();
    let request: Value = serde_json::from_str(intent.request.as_deref().unwrap()).unwrap();
    assert_eq!(
        lp(&mut k, &id)["instructions"],
        "You are Alice's helper.\n\nBe brief."
    );
    assert_eq!(
        body_of(&request)["instructions"],
        "You are Alice's helper.\n\nBe brief."
    );
    assert!(starts(&k).is_empty());
}

#[test]
fn ac4_a_stream_that_closes_before_completing_fails_the_turn_and_stores_nothing() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    drive_feed(
        &mut k,
        &id,
        claim,
        vec![sse_head(), delta("par"), item_done(&message("partial"))],
    );
    k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(
        turn(&mut k, &id),
        idle(
            Stop::Failed {
                error: "the response ended before it completed".into(),
                cause: None
            },
            None
        )
    );
    let l = lp(&mut k, &id);
    assert_eq!(l["steps"], 0);
    assert_eq!(l["next"], 1, "only the input is in the wire");
    assert_eq!(slots(&mut k).request, 0);
}

#[test]
fn s138_ac2_a_firing_without_origin_stops_the_pause_locally() {
    let mut k = kernel();
    assert_foreign_pause(&mut k);
}

#[test]
fn s138_ac2_a_disabled_owners_firing_falls_back_to_the_kernel_and_stops() {
    let mut k = kernel();
    k.host.firing_origin = Some("local/agent".into());
    k.arm_page_origin();
    k.timer("page-origin");
    assert_foreign_pause(&mut k);
}

#[test]
fn s138_ac2_another_owners_firing_stops_the_pause_locally() {
    let mut k = kernel();
    k.host.firing_origin = Some("bob".into());
    assert_foreign_pause(&mut k);
}

#[test]
fn s138_ac1_a_durable_pause_resumes_as_its_owner_after_restart() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, claim, 429, "application/json")
        .unwrap();
    k.drive_openai_event("alice", &id, claim, &usage_limit_body(1))
        .unwrap();
    assert!(matches!(
        k.drive_openai_end("alice", &id, claim, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    ));
    k.host.generation += 1;
    k.host.now += 1_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert!(matches!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    assert!(starts(&k).is_empty());
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
    assert!(rec(&mut k, &id)
        .deadlines
        .iter()
        .any(|d| d.what == "turn-deadline"));
}

fn assert_foreign_pause(k: &mut K) {
    let id = started(k, "alice", "s138");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, claim, 429, "application/json")
        .unwrap();
    k.drive_openai_event("alice", &id, claim, &usage_limit_body(1))
        .unwrap();
    assert!(matches!(
        k.drive_openai_end("alice", &id, claim, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    ));
    k.say("alice", &id, "queued", IN).unwrap();
    k.host.now += 1_000;
    let from = k.host.calls.len();
    k.timer(&format!("s/{id}"));
    assert!(matches!(
        turn(k, &id),
        Turn::Idle { stop: Stop::Failed { error, .. }, .. }
            if error == "Timer did not carry the session owner's authority; send again to continue"
    ));
    assert!(starts(k).is_empty());
    assert!(!k.host.calls[from..].iter().any(|c| matches!(
        c,
        HostCall::ToolsOpen { .. } | HostCall::ToolsDescribe { .. } | HostCall::ToolsCall { .. }
    )));
    assert!(rec(k, &id).deadlines.is_empty());
    assert_eq!(slots(k).timers, 0);
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    k.say("alice", &id, "continue", IN).unwrap();
    let intent = k.drive_begin("alice", &id).unwrap();
    assert_eq!(intent.input, IN);
    assert!(intent.request.is_some());
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    assert!(
        starts(k).is_empty(),
        "the firing and says sent no model request"
    );
}

fn usage_limit_body(secs: u64) -> Vec<u8> {
    json!({"error":{"type":"usage_limit_reached","code":"usage_limit_reached","message":"limit","plan_type":"plus","resets_in_seconds":secs}})
        .to_string()
        .into_bytes()
}

#[test]
fn ac5_a_usage_limit_pauses_until_the_reset_and_resumes_by_itself() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let first = k.drive_begin("alice", &id).unwrap();
    let body = first.request.clone().unwrap();
    drive_feed(
        &mut k,
        &id,
        first.turn,
        vec![head(429, "application/json"), usage_limit_body(60)],
    );
    let c = k.drive_openai_end("alice", &id, first.turn, None).unwrap();
    let until = k.host.now + 60_000;
    assert_eq!(
        c.pushes
            .iter()
            .filter(|p| p.value["type"] == "turn")
            .count(),
        1
    );
    assert_eq!(
        c.value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(until))
    );
    assert_eq!(turn(&mut k, &id), Turn::Paused { until: Some(until) }); // AGT-F-24 a usage limit pauses until the reset; AGT-F-10 paused until a time
    assert_eq!(
        rec(&mut k, &id).deadlines,
        [Deadline {
            what: "resume".into(),
            at: until
        }]
    );
    assert_eq!(timer_after(&k, &format!("s/{id}")), [1_800_000, 60_000]);
    assert_eq!(slots(&mut k).request, 0, "the stream's slot is free");
    assert_eq!(slots(&mut k).timers, 1);
    // `say` on the timed pause queues.
    k.say("alice", &id, "q", r#"[{"type":"text","text":"later"}]"#)
        .unwrap();
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    // The same drive resumes at the reset, with the same body.
    k.host.now = until;
    let resumed = k.drive_openai_end("alice", &id, first.turn, None).unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = resumed.value else {
        panic!("expected a resumed request")
    };
    assert_eq!(
        body_of(&serde_json::from_str::<Value>(&body).unwrap()),
        body_of(&serde_json::from_str::<Value>(&next).unwrap())
    );
    assert!(starts(&k).is_empty());
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
    assert_eq!(
        rec(&mut k, &id).deadlines,
        [Deadline {
            what: "turn-deadline".into(),
            at: until + 1_800_000
        }]
    );
    assert_eq!(slots(&mut k).timers, 1);
    drive_feed(
        &mut k,
        &id,
        first.turn,
        vec![
            sse_head(),
            item_done(&message("ok")),
            completed(4, 2, &[message("ok")]),
        ],
    );
    // The queued input remains available to a new owner drive.
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Idle {
            stop: Stop::Completed,
            ..
        }
    ));
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    let queued = k.drive_begin("alice", &id).unwrap();
    assert!(queued.request.is_some());
    assert!(k.queued("alice", &id).unwrap().is_empty());
}

#[test]
fn ac5_a_response_failed_with_a_usage_limit_pauses_with_no_time_and_say_resumes() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    let failed = json!({"type":"response.failed","response":{"error":{"code":"usage_limit_reached","message":"limit"}}});
    let pushes = drive_feed(
        &mut k,
        &id,
        claim,
        vec![sse_head(), failed.to_string().into_bytes()],
    );
    assert_eq!(
        pushes.iter().filter(|p| p.value["type"] == "turn").count(),
        1
    );
    assert_eq!(turn(&mut k, &id), Turn::Paused { until: None });
    assert!(rec(&mut k, &id).deadlines.is_empty());
    k.say("alice", &id, "k2", r#"[{"type":"text","text":"again"}]"#)
        .unwrap();
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    assert!(starts(&k).is_empty());
    let resumed = k.drive_begin("alice", &id).unwrap();
    assert!(
        resumed
            .request
            .as_deref()
            .is_some_and(|request| request.contains("again")),
        "the owner's next say starts a new driven request"
    );
}

#[test]
fn ac6_retries_back_off_then_pause_with_the_error_kept() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let timer = format!("s/{id}");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    for attempt in 1..=6u32 {
        let at = k.host.now;
        if attempt % 2 == 1 {
            k.drive_openai_head("alice", &id, claim, 500, "application/json")
                .unwrap();
            k.drive_openai_end("alice", &id, claim, None).unwrap();
        } else {
            k.drive_openai_end("alice", &id, claim, Some("idle-timeout"))
                .unwrap();
        }
        let ms = backoff_ms(attempt).unwrap();
        assert_eq!(lp(&mut k, &id)["state"], "retrying");
        assert_eq!(lp(&mut k, &id)["attempt"], attempt);
        assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
        assert_eq!(
            rec(&mut k, &id).deadlines,
            [
                Deadline {
                    what: "turn-deadline".into(),
                    at: 1_000_000 + 1_800_000
                },
                Deadline {
                    what: "retry".into(),
                    at: at + ms
                }
            ]
        );
        assert_eq!(*timer_after(&k, &timer).last().unwrap(), ms); // AGT-F-24 retry later with backoff, by timer
        k.host.now = at + ms;
        k.host.firing_origin = Some("alice".into());
        k.timer(&timer);
        assert!(
            starts(&k).is_empty(),
            "timer does not send outside the drive"
        );
        let next = k.drive_openai_end("alice", &id, claim, None).unwrap();
        assert!(matches!(
            next.value,
            Some(agent_kernel::openai::OpenAiNext::Request(_))
        ));
        assert_eq!(lp(&mut k, &id)["state"], "driving");
    }
    k.drive_openai_head("alice", &id, claim, 503, "application/json")
        .unwrap();
    k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(turn(&mut k, &id), Turn::Paused { until: None });
    let l = lp(&mut k, &id);
    assert_eq!(l["state"], "paused");
    assert_eq!(l["last-error"], "status 503");
    assert_eq!(
        rec(&mut k, &id).deadlines,
        [Deadline {
            what: "turn-deadline".into(),
            at: 1_000_000 + 1_800_000
        }]
    );
    assert_eq!(slots(&mut k).timers, 1);
    k.say("alice", &id, "k2", r#"[{"type":"text","text":"again"}]"#)
        .unwrap();
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    assert!(starts(&k).is_empty());
}

#[test]
fn ac6_a_400_ends_the_turn_with_the_error() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    let body = json!({"error":{"message":"bad model"}})
        .to_string()
        .into_bytes();
    drive_feed(
        &mut k,
        &id,
        claim,
        vec![head(400, "application/json"), body],
    );
    k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(
        turn(&mut k, &id),
        idle(
            Stop::Failed {
                error: "status 400: bad model".into(),
                cause: None
            },
            None
        )
    );
    assert_eq!(slots(&mut k).request, 0);
}

#[test]
fn ac7_interrupt_cancels_the_request_frees_its_slot_and_may_start_the_next() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.host.calls.clear();
    k.interrupt("alice", &id, None).unwrap();
    assert!(starts(&k).is_empty());
    assert_eq!(slots(&mut k).request, 0);
    assert_eq!(turn(&mut k, &id), idle(Stop::Interrupted, None));
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    // The cancelled drive's later response changes nothing.
    assert_eq!(
        k.drive_openai_end("alice", &id, claim, Some("cancelled"))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(turn(&mut k, &id), idle(Stop::Interrupted, None));
    // With a replacement.
    let id2 = started(&mut k, "alice", "k2");
    let old = k.drive_begin("alice", &id2).unwrap().turn;
    k.interrupt("alice", &id2, Some(r#"[{"type":"text","text":"instead"}]"#))
        .unwrap();
    assert!(starts(&k).is_empty());
    assert_eq!(
        k.drive_openai_head("alice", &id2, old, 200, "text/event-stream")
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(k.queued("alice", &id2).unwrap().len(), 1);
    assert_eq!(slots(&mut k).request, 0);
    let next = k.drive_begin("alice", &id2).unwrap();
    assert!(next.request.unwrap().contains("instead"));
    assert_eq!(slots(&mut k).request, 1);
}

#[test]
fn ac7_cancel_ends_the_stream_and_delete_removes_the_loop_and_the_wire() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.host.calls.clear();
    k.cancel("alice", &id).unwrap();
    assert!(starts(&k).is_empty());
    assert_eq!(slots(&mut k).request, 0);
    assert_eq!(turn(&mut k, &id), idle(Stop::Interrupted, None));
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    assert_eq!(
        k.drive_openai_end("alice", &id, claim, Some("cancelled"))
            .unwrap_err()
            .code(),
        "busy"
    );
    // A session with a long wire, a live request and a retry.
    let id2 = started(&mut k, "alice", "k2");
    let first = k.drive_begin("alice", &id2).unwrap();
    drive_feed(
        &mut k,
        &id2,
        first.turn,
        vec![
            sse_head(),
            completed(10, 5, &[message(&"x".repeat(100_000))]),
        ],
    );
    k.say("alice", &id2, "k3", r#"[{"type":"text","text":"more"}]"#)
        .unwrap();
    let second = k.drive_begin("alice", &id2).unwrap();
    assert!(second.request.is_some());
    assert!(k.state.get(&format!("wire/{id2}/0")).is_some());
    k.host.calls.clear();
    k.delete("alice", &id2).unwrap();
    assert!(starts(&k).is_empty());
    assert!(k.state.get(&format!("loop/{id2}")).is_none());
    let left: Vec<String> = k
        .state
        .entries()
        .map(|(a, _)| a.clone())
        .filter(|a| a.contains(&format!("/{id2}")) || a.starts_with(&format!("session/{id2}")))
        .collect();
    assert_eq!(left, Vec::<String>::new());
    assert_eq!(slots(&mut k).request, 0);
}

/// The deputy's r4 ruling (F4.2): a `start` or `say` whose request finds no slot, kernel-wide or
/// at its owner's cap, is refused `busy` and waits in no FIFO, so no other origin's call sends
/// it; the owner sends again once a slot is free, and an owner at her cap never blocks another.
#[test]
fn ac8_a_request_with_no_slot_is_refused_busy_and_an_owner_at_its_cap_never_blocks_another() {
    let mut k = kernel();
    crate::fixture_access::put(&mut k.state, "access/carol", br#"["o"]"#.to_vec()).unwrap();
    let mut a = Vec::new();
    let mut b = Vec::new();
    for n in 0..4 {
        let ai = started(&mut k, "alice", &format!("a{n}"));
        let bi = started(&mut k, "bob", &format!("b{n}"));
        assert!(k.drive_begin("alice", &ai).unwrap().request.is_some());
        assert!(k.drive_begin("bob", &bi).unwrap().request.is_some());
        a.push(ai);
        b.push(bi);
    }
    assert_eq!(slots(&mut k).request, 8);
    assert!(starts(&k).is_empty());
    // The ninth is refused, with nothing queued.
    let c = started(&mut k, "carol", "c0");
    assert!(matches!(
        k.drive_begin("carol", &c),
        Err(KernelError::Busy(_))
    ));
    assert_eq!(k.queued("carol", &c).unwrap().len(), 1);
    let sl = slots(&mut k);
    assert_eq!((sl.head, sl.tail), (0, 0));
    // Bob's request ends: nothing is sent in that call.
    let bob_turn = rec(&mut k, &b[0]).drive_turn;
    k.drive_openai_head("bob", &b[0], bob_turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("bob", &b[0], bob_turn, &completed(1, 1, &[message("x")]))
        .unwrap();
    assert!(starts(&k).is_empty());
    assert_eq!(slots(&mut k).request, 7);
    // Alice, at her cap, is still refused; carol's start, sent again, goes.
    let a4 = started(&mut k, "alice", "a4");
    assert!(matches!(
        k.drive_begin("alice", &a4),
        Err(KernelError::Busy(_))
    ));
    assert!(k.drive_begin("carol", &c).unwrap().request.is_some());
    assert_eq!(lp(&mut k, &c)["state"], "driving");
    assert_eq!(slots(&mut k).request, 8);
}

/// 9.5 "After a restart" (the deputy's cut, 2026-11-25): a running turn, requesting or retrying,
/// becomes `unknown` and sends nothing; a pause is kept.
#[test]
fn ac9_a_restart_stops_a_running_loop_unknown_and_keeps_pauses() {
    let mut k = kernel();
    let req = started(&mut k, "alice", "k1");
    let retry = started(&mut k, "alice", "k2");
    let paused = started(&mut k, "alice", "k3");
    let req_turn = k.drive_begin("alice", &req).unwrap().turn;
    let retry_turn = k.drive_begin("alice", &retry).unwrap().turn;
    let paused_turn = k.drive_begin("alice", &paused).unwrap().turn;
    // `retry`: a 500; `paused`: a usage limit.
    k.drive_openai_head("alice", &retry, retry_turn, 500, "application/json")
        .unwrap();
    k.drive_openai_end("alice", &retry, retry_turn, None)
        .unwrap();
    drive_feed(
        &mut k,
        &paused,
        paused_turn,
        vec![head(429, "application/json"), usage_limit_body(600)],
    );
    k.drive_openai_end("alice", &paused, paused_turn, None)
        .unwrap();
    let (rec_retry, rec_paused) = (rec(&mut k, &retry), rec(&mut k, &paused));
    k.host.generation = 2;
    k.list("nobody", None, 1).unwrap();
    for _ in 0..4 {
        k.timer("restart");
    }
    assert!(starts(&k).is_empty(), "nothing is sent");
    assert!(!rec_retry.deadlines.is_empty());
    for id in [&req, &retry] {
        assert_eq!(lp(&mut k, id)["state"], "idle");
        assert_eq!(turn(&mut k, id), Turn::Unknown);
        assert!(
            rec(&mut k, id).deadlines.is_empty(),
            "the retry deadline goes"
        );
    }
    assert_eq!(slots(&mut k).request, 0);
    assert_eq!(turn(&mut k, &paused), rec_paused.turn);
    assert_eq!(rec(&mut k, &paused).deadlines, rec_paused.deadlines);
    // The old drive cannot replay its request after the restart.
    assert_eq!(
        k.drive_openai_end("alice", &req, req_turn, None)
            .unwrap_err()
            .code(),
        "busy"
    );
}

/// With every slot of the new boot held, the step still only stops the turn: nothing waits.
#[test]
fn ac9_a_restart_with_no_slot_free_takes_no_place_in_the_fifo() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k1");
    k.drive_begin("alice", &id).unwrap();
    k.host.generation = 2;
    // Another owner's sessions take every slot of the new boot first.
    let mut other = Vec::new();
    for n in 0..4 {
        let next = started(&mut k, "bob", &format!("b{n}"));
        k.drive_begin("bob", &next).unwrap();
        other.push(next);
    }
    crate::fixture_access::put(&mut k.state, "access/carol", br#"["o"]"#.to_vec()).unwrap();
    for n in 0..4 {
        let next = started(&mut k, "carol", &format!("c{n}"));
        k.drive_begin("carol", &next).unwrap();
        other.push(next);
    }
    assert_eq!(slots(&mut k).request, 8);
    let r = k.read("alice", &id, 0, None, 1);
    assert!(r.is_ok());
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    assert!(lp(&mut k, &id)["wait"].is_null());
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
}

#[test]
fn ac10_a_body_over_the_budget_fails_the_turn_and_the_next_say_restarts_from_a_summary() {
    let mut k = kernel();
    let big = "y".repeat(250_000);
    let id = started(&mut k, "alice", "k");
    for n in 0..5 {
        let claim = k.drive_begin("alice", &id).unwrap().turn;
        let m = message(&format!("{n}:{big}"));
        drive_feed(
            &mut k,
            &id,
            claim,
            vec![sse_head(), item_done(&m), completed(1, 1, &[m])],
        );
        if n < 4 {
            k.say(
                "alice",
                &id,
                &format!("s{n}"),
                r#"[{"type":"text","text":"more"}]"#,
            )
            .unwrap();
        }
    }
    let before = starts(&k).len();
    k.say("alice", &id, "s9", r#"[{"type":"text","text":"and more"}]"#)
        .unwrap();
    assert_eq!(starts(&k).len(), before, "a say sends no model request");
    let too_large = k.drive_begin("alice", &id);
    assert!(
        too_large.is_err()
            || matches!(
                turn(&mut k, &id),
                Turn::Idle {
                    stop: Stop::Failed { .. },
                    ..
                }
            ),
        "claim={too_large:?}, turn={:?}",
        turn(&mut k, &id)
    );
    let Turn::Idle {
        stop: Stop::Failed { error, .. },
        ..
    } = turn(&mut k, &id)
    else {
        panic!("not failed")
    };
    assert_eq!(error, "too-large");
    assert_eq!(slots(&mut k).request, 0);
    // The next say restarts from the text of the last assistant messages, newest kept.
    k.say(
        "alice",
        &id,
        "s10",
        r#"[{"type":"text","text":"start again"}]"#,
    )
    .unwrap();
    let intent = k.drive_begin("alice", &id).unwrap();
    let request: Value = serde_json::from_str(intent.request.as_deref().unwrap()).unwrap();
    assert_eq!(starts(&k).len(), before);
    let b = body_of(&request);
    let input = b["input"].as_array().unwrap();
    assert_eq!(input.len(), 2);
    let summary = input[0]["content"][0]["text"].as_str().unwrap();
    assert_eq!(summary.len(), 32 * 1024);
    assert!(summary.ends_with('y'));
    assert_eq!(input[1]["content"][0]["text"], "start again");
    assert_eq!(lp(&mut k, &id)["state"], "driving");
    assert!(lp(&mut k, &id).get("too-large").is_none());
}

#[test]
fn ac11_the_calls_of_a_response_are_answered_aborted_and_the_next_request_goes() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    let out = [message("calling"), call("call_1"), call("call_2")];
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("alice", &id, claim, &item_done(&out[1]))
        .unwrap();
    let next = k
        .drive_openai_event("alice", &id, claim, &completed(9, 3, &out))
        .unwrap();
    // The same drive receives the continuation request with aborted outputs.
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = next.value else {
        panic!("expected a continuation request: {:?}", next.value)
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    let input = body_of(&request)["input"].clone();
    let input = input.as_array().unwrap();
    let types: Vec<&str> = input.iter().map(|i| i["type"].as_str().unwrap()).collect();
    assert_eq!(
        types,
        [
            "message",
            "message",
            "function_call",
            "function_call",
            "function_call_output",
            "function_call_output"
        ]
    );
    assert_eq!(input[4]["call_id"], "call_1");
    assert_eq!(input[4]["output"], "aborted");
    assert_eq!(input[5]["call_id"], "call_2");
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
    assert!(
        starts(&k).is_empty(),
        "the continuation remains in the owner drive"
    );
    assert_eq!(slots(&mut k).request, 1);
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
}

#[test]
fn the_loop_state_round_trips_with_its_wire() {
    use agent_kernel::openai::run::{LoopState, Phase};
    let ls = LoopState {
        phase: Phase::Requesting {
            stream: "t1".into(),
            attempt: 2,
        },
        model: "gpt-5".into(),
        instructions: "x".into(),
        last_error: Some("e".into()),
        ..LoopState::default()
    };
    let bytes = serde_json::to_vec(&ls).unwrap();
    let back: LoopState = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(back, ls);
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["state"], "requesting");
    assert_eq!(v["attempt"], 2);
    assert_eq!(v["wire-chunks"], json!([]));
}

/// Direct attach readers see only committed, indexed entries. The wrapper's
/// S424-7 broadcaster tests own bounded backpressure and reader cancellation.
#[test]
fn a_direct_attach_replays_the_complete_driven_response_once() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let before = k.attach_snapshot("alice", &id, 0).unwrap();
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("alice", &id, claim, &delta("a"))
        .unwrap();
    k.drive_openai_event("alice", &id, claim, &item_done(&message("a")))
        .unwrap();
    let ended = k
        .drive_openai_event("alice", &id, claim, &completed(1, 1, &[message("a")]))
        .unwrap();
    assert_eq!(ended.value, Some(agent_kernel::openai::OpenAiNext::Done));
    let after = k.attach_snapshot("alice", &id, before.through).unwrap();
    let entries: Vec<Value> = after
        .replay
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(entries
        .iter()
        .any(|e| e["kind"] == "message" && e["body"]["content"][0]["text"] == "a"));
    assert_eq!(entries.last().unwrap()["kind"], "turn");
    assert_eq!(after.turn, idle(Stop::Completed, Some(2)));
    let indexes: Vec<u64> = entries.iter().map(|e| e["i"].as_u64().unwrap()).collect();
    assert!(indexes.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(indexes.last().copied(), Some(after.through));
    assert_eq!(
        k.drive_openai_event("alice", &id, claim, &completed(1, 1, &[message("a")]))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(
        k.attach_snapshot("alice", &id, before.through).unwrap(),
        after
    );
}

#[test]
fn items_of_a_stream_that_is_no_longer_the_loops_are_ignored() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let old = k.drive_begin("alice", &id).unwrap().turn;
    k.interrupt("alice", &id, Some(r#"[{"type":"text","text":"instead"}]"#))
        .unwrap();
    // The cancelled claim's late items change nothing.
    let before = k.state.len();
    assert_eq!(
        k.drive_openai_event("alice", &id, old, &completed(1, 1, &[]))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(k.state.len(), before);
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
}

// ---- review r1

/// F1.4 (9.7 "Revoking", case 74): a `resume` deadline of a profile the owner may no longer use
/// leaves the turn `paused` with no time and sends nothing.
#[test]
fn ac1_r1_f1_4_a_revoked_profile_refuses_drive_and_preserves_queue() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let intent = k.drive_begin("alice", &id).unwrap();
    assert!(intent.request.is_some());
    k.drive_openai_head("alice", &id, intent.turn, 429, "application/json")
        .unwrap();
    k.drive_openai_event("alice", &id, intent.turn, &usage_limit_body(60))
        .unwrap();
    k.drive_openai_end("alice", &id, intent.turn, None).unwrap();
    let until = k.host.now + 60_000;
    assert_eq!(turn(&mut k, &id), Turn::Paused { until: Some(until) });
    k.say("alice", &id, "queued-after-pause", IN).unwrap();
    let queued = k.queued("alice", &id).unwrap();
    assert_eq!(queued.len(), 1);
    k.state.put("access/alice", b"[]".to_vec()).unwrap();
    k.host.now = until;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    assert_eq!(turn(&mut k, &id), Turn::Paused { until: None });
    assert!(
        starts(&k).is_empty(),
        "the revoked pause sends no host request"
    );
    assert_eq!(k.drive_begin("alice", &id).unwrap_err().code(), "refused");
    assert_eq!(k.queued("alice", &id).unwrap(), queued);
    assert_eq!(lp(&mut k, &id)["state"], "paused");
    assert!(rec(&mut k, &id).deadlines.is_empty());
    assert_eq!(slots(&mut k).timers, 0);
}

/// F1.3 (9.5 Items): a delta of a request that completed is not pushed into the next turn.
#[test]
fn r1_f1_3_a_late_delta_of_a_completed_request_is_ignored() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    k.attach("alice", &id, 0).unwrap();
    let first = k.drive_begin("alice", &id).unwrap();
    drive_feed(
        &mut k,
        &id,
        first.turn,
        vec![
            sse_head(),
            item_done(&message("one")),
            completed(1, 1, &[message("one")]),
        ],
    );
    k.say("alice", &id, "q", r#"[{"type":"text","text":"two"}]"#)
        .unwrap();
    let second = k.drive_begin("alice", &id).unwrap();
    assert_ne!(first.turn, second.turn);
    k.host.calls.clear();
    assert_eq!(
        k.drive_openai_event("alice", &id, first.turn, &delta("late"))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::Push { .. })));
}

/// F1.2 (S40-2 `error_body`): a non-2xx body the host splits is classified over its items
/// joined.
#[test]
fn r1_f1_2_a_split_usage_limit_body_pauses_until_the_reset() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    let body = usage_limit_body(60);
    let (a, b) = body.split_at(body.len() / 2);
    drive_feed(
        &mut k,
        &id,
        claim,
        vec![head(429, "application/json"), a.to_vec(), b.to_vec()],
    );
    k.drive_openai_end("alice", &id, claim, None).unwrap();
    let until = k.host.now + 60_000;
    assert_eq!(turn(&mut k, &id), Turn::Paused { until: Some(until) });
    assert_eq!(slots(&mut k).request, 0);
}

/// F1.2: a split body is classified once its items joined read as JSON (else at `ended`).
#[test]
fn r1_f1_2_a_split_error_body_is_classified_once_its_joined_items_read() {
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    let body = br#"{"error":{"message":"bad model name"}}"#;
    let (a, b) = body.split_at(10);
    drive_feed(
        &mut k,
        &id,
        claim,
        vec![head(400, "application/json"), a.to_vec()],
    );
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
    k.drive_openai_event("alice", &id, claim, b).unwrap();
    k.drive_openai_end("alice", &id, claim, None).unwrap();
    let page = k.read("alice", &id, 0, None, 20).unwrap();
    let t = turn(&mut k, &id);
    assert!(
        matches!(&t, Turn::Idle { stop: Stop::Failed { error, .. }, .. } if error.contains("bad model name")),
        "{t:?} {:?}",
        page.entries
    );
    assert_eq!(slots(&mut k).request, 0);
}

fn kinds(k: &mut K, id: &str) -> Vec<String> {
    k.read("alice", id, 0, None, 50)
        .unwrap()
        .entries
        .iter()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

/// F1.6 (9.5 "Compaction items"): a compaction the server returns is marked by one
/// `compaction` entry, whether it streamed or came only in `response.completed`.
#[test]
fn r1_f1_6_a_server_compaction_writes_one_compaction_entry() {
    let comp = json!({"type":"compaction","id":"cmp","encrypted_content":"c"});
    // Streamed as an item, then in the output.
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    drive_feed(
        &mut k,
        &id,
        claim,
        vec![
            sse_head(),
            item_done(&comp),
            item_done(&message("ok")),
            completed(1, 1, &[comp.clone(), message("ok")]),
        ],
    );
    let ks = kinds(&mut k, &id);
    assert_eq!(
        ks.iter().filter(|k| *k == "compaction").count(),
        1,
        "{ks:?}"
    );
    assert!(!ks.iter().any(|k| k == "unknown"), "{ks:?}");
    // Only in the output of `response.completed`.
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    drive_feed(
        &mut k,
        &id,
        claim,
        vec![sse_head(), completed(1, 1, &[comp.clone(), message("ok")])],
    );
    let ks = kinds(&mut k, &id);
    assert_eq!(
        ks.iter().filter(|k| *k == "compaction").count(),
        1,
        "{ks:?}"
    );
}

// ---- review r2

/// F2.3 (9.3, 9.5 "Compaction items"): a compaction that came only in `response.completed` whose
/// `compaction` entry cannot be stored past the quota stops the turn `stopped {quota}`; the
/// completion does not overwrite that stop with `completed`, and no request follows.
#[test]
fn review_completion_only_compaction_preserves_quota_stop() {
    let comp = json!({"type":"compaction","id":"cmp","encrypted_content":"c"});
    let mut k = kernel();
    let id = started(&mut k, "alice", "k");
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.limits.owner_bytes = Usage::load(&mut k.state, "quota/alice").bytes;
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(1, 1, &[comp, message("ok")]),
    )
    .unwrap();
    let turn = rec(&mut k, &id).turn;
    assert!(
        matches!(&turn, Turn::Idle { stop: Stop::Stopped { limit }, .. } if limit == "quota"),
        "{turn:?}"
    );
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    assert!(starts(&k).is_empty(), "no request follows");
}

#[test]
fn regress_s138_a_page_owned_pause_resumes_at_the_reset() {
    let mut k = kernel();
    crate::fixture_access::put(&mut k.state, "access/page", br#"["o"]"#.to_vec()).unwrap();
    let id = started(&mut k, "page", "page");
    k.arm_page_origin();
    k.host.firing_origin = Some("published/kernel".into());
    k.timer("page-origin");
    let claim = k.drive_begin("page", &id).unwrap().turn;
    k.drive_openai_head("page", &id, claim, 429, "application/json")
        .unwrap();
    k.drive_openai_event("page", &id, claim, &usage_limit_body(1))
        .unwrap();
    assert!(matches!(
        k.drive_openai_end("page", &id, claim, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    ));

    k.host.now += 1_000;
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("page", &id, claim, None).unwrap();
    assert!(matches!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    assert!(starts(&k).is_empty());
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
}

// ---- S180-2: the S138 polish of PR #61 (r1 P1.1, P1.2, P1.5, P1.7, P1.8)

fn paused_for(k: &mut K, owner: &str, key: &str, secs: u64) -> String {
    let id = started(k, owner, key);
    let turn = k.drive_begin(owner, &id).unwrap().turn;
    k.drive_openai_head(owner, &id, turn, 429, "application/json")
        .unwrap();
    k.drive_openai_event(owner, &id, turn, &usage_limit_body(secs))
        .unwrap();
    let next = k.drive_openai_end(owner, &id, turn, None).unwrap();
    assert!(matches!(
        next.value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    ));
    id
}

/// P1.1: an early (not yet due) firing from a foreign origin is not rearmed: the session stops
/// locally at once, with no timer left (9.5 AGT-T-138: the check comes before the rearm).
#[test]
fn s180_p1_1_an_early_foreign_firing_is_denied_not_rearmed() {
    let mut k = kernel();
    let id = paused_for(&mut k, "alice", "k", 60);
    k.host.now += 1_000;
    k.host.firing_origin = Some("bob".into());
    let before = timer_after(&k, &format!("s/{id}")).len();
    k.timer(&format!("s/{id}"));
    assert_eq!(
        timer_after(&k, &format!("s/{id}")).len(),
        before,
        "no rearm"
    );
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Idle {
            stop: Stop::Failed { .. },
            ..
        }
    ));
    assert!(rec(&mut k, &id).deadlines.is_empty());
    assert_eq!(slots(&mut k).timers, 0);
    // the owner sends again to continue
    k.say("alice", &id, "go", IN).unwrap();
    let intent = k.drive_begin("alice", &id).unwrap();
    assert_eq!(intent.input, IN);
    assert!(intent.request.is_some());
    assert!(
        starts(&k).is_empty(),
        "the owner drive owns the next request"
    );
}

/// P1.2: the wrapper's `CallHost` passes the firing origin on to the kernel.
#[test]
fn s180_p1_2_call_host_passes_the_firing_origin_through() {
    let mut k = kernel();
    let id = paused_for(&mut k, "alice", "k", 60);
    k.host.now += 61_000;
    k.host.firing_origin = Some("alice".into());
    let (r, state, host) = call::run(k.state.into_inner(), k.host, |k| {
        k.timer(&format!("s/{id}"));
        Ok(())
    });
    r.unwrap();
    let mut k = Kernel::new(state, host);
    let claim = rec(&mut k, &id).drive_turn;
    let next = k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert!(matches!(
        next.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    assert!(
        matches!(turn(&mut k, &id), Turn::Running { .. }),
        "the owner's origin resumed it: {:?}",
        turn(&mut k, &id)
    );
    assert!(
        starts(&k).is_empty(),
        "the timer sent no request outside drive"
    );
}

/// P1.5: when the restart step of a firing fails, the session's timer is set again only if the
/// firing carries the owner (`lost_step`); a foreign one arms nothing.
#[test]
fn s180_p1_5_a_lost_step_rearms_only_under_the_owners_origin() {
    for (origin, rearmed) in [("alice", true), ("bob", false)] {
        let mut k = kernel();
        // A claimed running turn with a retry deadline: its restart step ends it `unknown`,
        // which writes the transcript.
        let id = started(&mut k, "alice", "k");
        k.drive_begin("alice", &id).unwrap();
        let mut r = rec(&mut k, &id);
        r.deadlines.push(Deadline {
            what: "retry".into(),
            at: k.host.now + 60_000,
        });
        r.chunks = (1..=agent_kernel::transcript::MAX_CHUNKS as u64).collect();
        r.save(&mut k.state).unwrap();
        k.host.generation += 1;
        k.host.now += 1_000;
        k.host.firing_origin = Some(origin.into());
        let before = timer_after(&k, &format!("s/{id}")).len();
        k.timer(&format!("s/{id}"));
        assert_eq!(rec(&mut k, &id).boot, 1, "the step failed ({origin})");
        let armed = timer_after(&k, &format!("s/{id}")).len() - before;
        assert_eq!(armed, usize::from(rearmed), "{origin}");
    }
}

/// P1.7 (9.5 AGT-T-138 note): a timer armed inside another origin's call fires with that origin,
/// so the owner's resume (or ask expiry) fails `timer-origin`, not as it was due. It fails safe:
/// no request goes out, and the owner sends again to continue.
#[test]
fn s180_p1_7_a_timer_armed_in_another_origins_call_fails_timer_origin() {
    let mut k = kernel();
    let id = paused_for(&mut k, "alice", "k", 60);
    k.host.now += 61_000;
    // the host fires it with the origin of the call that armed it
    k.host.firing_origin = Some("bob".into());
    let n = starts(&k).len();
    k.timer(&format!("s/{id}"));
    assert_eq!(starts(&k).len(), n, "no request under bob's origin");
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Idle { stop: Stop::Failed { error, .. }, .. } if error.contains("send again")
    ));
}

/// P1.8: a denied firing on an already idle session that still has a deadline writes no
/// `idle {failed}` entry and leaves its stop as it was.
#[test]
fn s180_p1_8_a_denied_firing_on_an_idle_session_writes_no_failed_idle() {
    let mut k = kernel();
    let id = answered(&mut k, "alice", "k", "done");
    let mut r = rec(&mut k, &id);
    r.deadlines.push(Deadline {
        what: "idle".into(),
        at: k.host.now + 10_000,
    });
    r.save(&mut k.state).unwrap();
    let was = turn(&mut k, &id);
    let entries_before = k.read("alice", &id, 0, None, 256).unwrap().entries.len();
    k.host.now += 20_000;
    k.host.firing_origin = Some("bob".into());
    k.timer(&format!("s/{id}"));
    assert_eq!(turn(&mut k, &id), was);
    let after = k.read("alice", &id, 0, None, 256).unwrap().entries.len();
    assert_eq!(after, entries_before);
    assert!(rec(&mut k, &id).deadlines.is_empty());
}
