//! S134-2: every turn stops at its limits (TECHNICAL 9.7 "Limits" and "Usage", 9.5): the OpenAI
//! loop's step, tool-error and token caps with the one tool-free summary step, the Claude
//! `error_max_turns` stop, and the Claude context sample or clear.

use agent_kernel::active::Slots;
use agent_kernel::adapters::claude::ClaudeAdapter;
use agent_kernel::*;
use serde_json::{json, Value};

type K = Kernel<MemState, FakeHost>;

const IN: &str = r#"[{"type":"text","text":"hi"}]"#;
const MORE: &str = r#"[{"type":"text","text":"more"}]"#;

fn tool(name: &str) -> Tool {
    Tool {
        name: name.into(),
        description: format!("does {name}"),
        input_schema: r#"{"type":"object","properties":{}}"#.into(),
        parallel: true,
        idempotent: false,
    }
}

/// An OpenAI kernel whose profile `o` has `extra` fields (limits, deny...).
fn kernel(extra: &str) -> K {
    let profile = format!(
        r#"{{"backend":"openai","model":"gpt-5","system-prompt":{{"replace":"x"}},"toolsets":["notes"],"allow":["notes_a","notes_b"]{extra}}}"#
    );
    let mut st = MemState::new();
    st.put("profile/o", profile.into_bytes()).unwrap();
    crate::fixture_access::put(&mut st, "access/alice", br#"["o"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    let host = FakeHost {
        generation: 1,
        now: 1_000_000,
        tools: vec![tool("notes_a"), tool("notes_b"), tool("notes_c")],
        ..FakeHost::default()
    };
    Kernel::new(st, host)
}

fn rec(k: &mut K, id: &str) -> Record {
    Record::load(&mut k.state, id).unwrap()
}

fn lp(k: &mut K, id: &str) -> Value {
    serde_json::from_slice(&k.state.get(&format!("loop/{id}")).unwrap()).unwrap()
}

fn starts(k: &K) -> Vec<Value> {
    k.host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::HttpsStart { request } => {
                let r: Value = serde_json::from_str(request).unwrap();
                Some(serde_json::from_str(r["body"].as_str().unwrap()).unwrap())
            }
            _ => None,
        })
        .collect()
}

fn ran(k: &K) -> Vec<String> {
    k.host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::ToolsCall { key, .. } => Some(key.rsplit('/').next().unwrap().to_string()),
            _ => None,
        })
        .collect()
}

fn call(id: &str, name: &str) -> Value {
    json!({"type":"function_call","id":"fc","call_id":id,"name":name,"arguments":"{}"})
}

fn text(t: &str) -> Value {
    json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":t}]})
}

/// A `response.completed` with `usage` as `(input, output)`, or none.
fn done(output: &[Value], usage: Option<(u64, u64)>) -> Vec<u8> {
    let mut r = json!({"id":"r","output":output});
    if let Some((i, o)) = usage {
        r["usage"] = json!({"input_tokens": i, "output_tokens": o});
    }
    json!({"type":"response.completed","response":r})
        .to_string()
        .into_bytes()
}

fn start(k: &mut K) -> String {
    k.start("alice", "k", "o", "{}", IN).unwrap().value
}

fn driven_start(k: &mut K) -> (String, u64) {
    let id = start(k);
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    let described = k
        .toolset_described(
            "alice",
            &id,
            turn,
            vec![tool("notes_a"), tool("notes_b"), tool("notes_c")],
        )
        .unwrap();
    assert!(matches!(
        described.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    (id, turn)
}

fn driven_reply(
    k: &mut K,
    id: &str,
    turn: u64,
    output: &[Value],
    usage: Option<(u64, u64)>,
) -> Option<agent_kernel::openai::OpenAiNext> {
    k.drive_openai_head("alice", id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("alice", id, turn, &done(output, usage))
        .unwrap()
        .value
}

fn driven_tool_end(
    k: &mut K,
    id: &str,
    turn: u64,
    call_id: &str,
    ok: bool,
) -> Option<agent_kernel::openai::OpenAiNext> {
    let result = if ok {
        Ok(r#"{"ok":1}"#.into())
    } else {
        Err(agent_kernel::openai::tools::ToolFailure {
            code: "boom".into(),
            message: "m".into(),
        })
    };
    k.tool_call_end("alice", id, turn, call_id, result)
        .unwrap()
        .value
}

fn stop_of(k: &mut K, id: &str) -> Stop {
    match rec(k, id).turn {
        Turn::Idle { stop, .. } => stop,
        t => panic!("not idle: {t:?}"),
    }
}

fn stopped(limit: &str) -> Stop {
    Stop::Stopped {
        limit: limit.into(),
    }
}

fn outputs(req: &Value) -> Vec<(String, String)> {
    req["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["type"] == "function_call_output")
        .map(|i| {
            (
                i["call_id"].as_str().unwrap().to_string(),
                i["output"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

// ---- AC1, AC2: max-turns and the summary step

#[test]
fn ac1_max_turns_aborts_the_calls_and_sends_one_tool_free_summary() {
    let mut k = kernel(r#","max-turns":2"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], Some((10, 5)));
    let ready = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(ready.value.len(), 1);
    assert_eq!(ready.value[0].call_id, "c1");
    let second = k
        .tool_call_end("alice", &id, turn, "c1", Ok(r#"{"ok":1}"#.into()))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(second)) = second.value else {
        panic!("expected second request")
    };
    // Step 2 reaches the cap and calls a tool.
    let second: Value = serde_json::from_str(&second).unwrap();
    assert!(
        serde_json::from_str::<Value>(second["body"].as_str().unwrap())
            .unwrap()
            .get("tools")
            .is_some()
    );
    let summary = driven_reply(&mut k, &id, turn, &[call("c2", "notes_a")], Some((10, 5)));
    assert!(
        k.tool_calls_ready("alice", &id, turn)
            .unwrap()
            .value
            .is_empty(),
        "no job starts for the capped step"
    );
    let Some(agent_kernel::openai::OpenAiNext::Request(summary)) = summary else {
        panic!("expected one summary request")
    };
    let summary: Value = serde_json::from_str(&summary).unwrap();
    let body: Value = serde_json::from_str(summary["body"].as_str().unwrap()).unwrap();
    assert!(body.get("tools").is_none(), "tool-free: {body}"); // AGT-F-36 one extra summary step has no tools
    assert!(outputs(&body).contains(&("c2".into(), "aborted".into())));
    assert_eq!(lp(&mut k, &id)["summary"], true);
    assert!(rec(&mut k, &id).turn.is_active());
    // Its text completes the turn at the limit.
    driven_reply(&mut k, &id, turn, &[text("summary")], Some((10, 5)));
    assert_eq!(stop_of(&mut k, &id), stopped("model-steps")); // AGT-F-36 the stop names the limit
    assert!(starts(&k).is_empty());
    assert!(lp(&mut k, &id).get("summary").is_none());
}

#[test]
fn ac1_a_retry_of_the_summary_is_tool_free_again() {
    let mut k = kernel(r#","max-turns":1"#);
    let (id, turn) = driven_start(&mut k);
    let first = driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], Some((10, 5)));
    let Some(agent_kernel::openai::OpenAiNext::Request(first)) = first else {
        panic!("expected summary")
    };
    let first: Value = serde_json::from_str(&first).unwrap();
    assert!(
        serde_json::from_str::<Value>(first["body"].as_str().unwrap())
            .unwrap()
            .get("tools")
            .is_none()
    );
    k.drive_openai_head("alice", &id, turn, 503, "application/json")
        .unwrap();
    k.drive_openai_end("alice", &id, turn, None).unwrap();
    assert_eq!(lp(&mut k, &id)["state"], "retrying");
    k.host.now += 1_000;
    let retry = k.drive_openai_end("alice", &id, turn, None).unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(retry)) = retry.value else {
        panic!("expected retry")
    };
    let retry: Value = serde_json::from_str(&retry).unwrap();
    assert!(
        serde_json::from_str::<Value>(retry["body"].as_str().unwrap())
            .unwrap()
            .get("tools")
            .is_none(),
        "the retry is tool-free"
    );
    assert_eq!(lp(&mut k, &id)["summary"], true);
}

#[test]
fn ac1_a_summary_that_calls_a_tool_runs_nothing() {
    let mut k = kernel(r#","max-turns":1"#);
    let (id, turn) = driven_start(&mut k);
    assert!(matches!(
        driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], Some((10, 5))),
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    assert_eq!(
        driven_reply(&mut k, &id, turn, &[call("c2", "notes_b")], Some((10, 5))),
        Some(agent_kernel::openai::OpenAiNext::Done),
        "no second summary"
    );
    assert!(
        k.tool_calls_ready("alice", &id, turn).is_err(),
        "no job starts"
    );
    assert_eq!(stop_of(&mut k, &id), stopped("model-steps"));
}

#[test]
fn ac2_a_final_text_at_the_step_cap_completes_with_no_extra_request() {
    let mut k = kernel(r#","max-turns":1"#);
    let (id, turn) = driven_start(&mut k);
    assert_eq!(
        driven_reply(&mut k, &id, turn, &[text("done")], Some((10, 5))),
        Some(agent_kernel::openai::OpenAiNext::Done)
    );
    assert_eq!(stop_of(&mut k, &id), Stop::Completed);
    assert!(starts(&k).is_empty());
}

// ---- AC3: max-tool-errors

#[test]
fn ac3_two_failures_in_a_row_stop_and_abort_the_rest_without_counting() {
    let mut k = kernel(r#","max-tool-errors":2"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(
        &mut k,
        &id,
        turn,
        &[
            call("c1", "notes_a"),
            call("c2", "notes_a"),
            call("c3", "notes_b"),
        ],
        Some((10, 5)),
    );
    assert_eq!(
        k.tool_calls_ready("alice", &id, turn).unwrap().value.len(),
        3
    );
    driven_tool_end(&mut k, &id, turn, "c1", false);
    assert_eq!(lp(&mut k, &id)["tool-errors-in-a-row"], 1);
    driven_tool_end(&mut k, &id, turn, "c2", false);
    assert_eq!(stop_of(&mut k, &id), stopped("max-tool-errors")); // AGT-F-36 consecutive failed tool calls
    assert!(starts(&k).is_empty(), "no further request");
    assert!(lp(&mut k, &id).get("tool-errors-in-a-row").is_none());
    assert!(k.tool_calls_ready("alice", &id, turn).is_err());
    // The open call got `aborted`: the next input's request carries it.
    k.say("alice", &id, "k2", MORE).unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            next.turn,
            vec![tool("notes_a"), tool("notes_b"), tool("notes_c")],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected next request")
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    let body: Value = serde_json::from_str(request["body"].as_str().unwrap()).unwrap();
    let outs = outputs(&body);
    assert!(outs.contains(&("c3".into(), "aborted".into())), "{outs:?}");
}

#[test]
fn ac3_a_profile_denial_counts_as_a_failure() {
    let mut k = kernel(r#","max-tool-errors":2,"deny":["notes_c"]"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(
        &mut k,
        &id,
        turn,
        &[call("c1", "notes_c"), call("c2", "notes_a")],
        Some((10, 5)),
    );
    let ready = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(
        ready
            .value
            .iter()
            .map(|c| c.call_id.as_str())
            .collect::<Vec<_>>(),
        ["c2"]
    );
    driven_tool_end(&mut k, &id, turn, "c2", false);
    assert_eq!(stop_of(&mut k, &id), stopped("max-tool-errors"));
    assert!(starts(&k).is_empty());
}

#[test]
fn ac3_a_success_between_two_failures_resets_the_streak() {
    let mut k = kernel(r#","max-tool-errors":2"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], Some((10, 5)));
    assert_eq!(
        k.tool_calls_ready("alice", &id, turn).unwrap().value.len(),
        1
    );
    driven_tool_end(&mut k, &id, turn, "c1", false);
    assert_eq!(lp(&mut k, &id)["tool-errors-in-a-row"], 1);
    driven_reply(&mut k, &id, turn, &[call("c2", "notes_a")], Some((10, 5)));
    assert_eq!(
        k.tool_calls_ready("alice", &id, turn).unwrap().value.len(),
        1
    );
    driven_tool_end(&mut k, &id, turn, "c2", true);
    assert!(lp(&mut k, &id).get("tool-errors-in-a-row").is_none());
    driven_reply(&mut k, &id, turn, &[call("c3", "notes_a")], Some((10, 5)));
    assert_eq!(
        k.tool_calls_ready("alice", &id, turn).unwrap().value.len(),
        1
    );
    driven_tool_end(&mut k, &id, turn, "c3", false);
    assert!(rec(&mut k, &id).turn.is_active(), "the streak is 1 again");
    assert!(starts(&k).is_empty());
}

// ---- AC4, AC5: max-tokens

#[test]
fn ac4_a_response_over_the_token_cap_starts_no_job() {
    let mut k = kernel(r#","max-tokens":100"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], Some((60, 50)));
    assert_eq!(stop_of(&mut k, &id), stopped("max-tokens"));
    assert!(starts(&k).is_empty());
    k.say("alice", &id, "k2", MORE).unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    assert_eq!(next.turn, turn + 1);
    let described = k
        .toolset_described(
            "alice",
            &id,
            next.turn,
            vec![tool("notes_a"), tool("notes_b"), tool("notes_c")],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected next request")
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    let body: Value = serde_json::from_str(request["body"].as_str().unwrap()).unwrap();
    assert!(outputs(&body).contains(&("c1".into(), "aborted".into())));
}

#[test]
fn ac4_a_final_text_over_the_token_cap_stops_instead_of_completing() {
    let mut k = kernel(r#","max-tokens":100"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(&mut k, &id, turn, &[text("big")], Some((60, 50)));
    assert_eq!(stop_of(&mut k, &id), stopped("max-tokens"));
}

#[test]
fn ac4_the_token_cap_wins_over_the_step_cap() {
    let mut k = kernel(r#","max-tokens":100,"max-turns":1"#);
    let (id, turn) = driven_start(&mut k);
    let next = driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], Some((60, 50)));
    assert_eq!(stop_of(&mut k, &id), stopped("max-tokens"));
    assert_eq!(
        next,
        Some(agent_kernel::openai::OpenAiNext::Done),
        "no summary step"
    );
}

#[test]
fn ac4_tokens_add_up_over_the_steps_of_the_turn() {
    let mut k = kernel(r#","max-tokens":100"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], Some((30, 20)));
    assert_eq!(
        k.tool_calls_ready("alice", &id, turn).unwrap().value.len(),
        1
    );
    k.tool_call_end("alice", &id, turn, "c1", Ok(r#"{"ok":1}"#.into()))
        .unwrap();
    assert_eq!(lp(&mut k, &id)["turn-tokens"], 50); // AGT-F-36 input plus output tokens within the turn
    driven_reply(&mut k, &id, turn, &[text("end")], Some((30, 30)));
    assert_eq!(stop_of(&mut k, &id), stopped("max-tokens"));
}

#[test]
fn ac5_a_token_cap_and_a_response_without_usage_fails_the_turn() {
    let mut k = kernel(r#","max-tokens":100"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], None);
    assert!(ran(&k).is_empty());
    assert_eq!(
        stop_of(&mut k, &id),
        Stop::Failed {
            error: "usage-unavailable".into(), // AGT-F-36 missing usage under a token cap fails the turn
            cause: None
        }
    );
}

#[test]
fn ac5_without_a_token_cap_a_response_without_usage_goes_on() {
    let mut k = kernel("");
    let (id, turn) = driven_start(&mut k);
    driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], None);
    assert_eq!(
        k.tool_calls_ready("alice", &id, turn).unwrap().value.len(),
        1
    );
    assert!(rec(&mut k, &id).turn.is_active());
}

// ---- AC6: counters

#[test]
fn ac6_a_new_turn_gets_the_full_budget_again() {
    let mut k = kernel(r#","max-tokens":100"#);
    let (id, turn) = driven_start(&mut k);
    driven_reply(&mut k, &id, turn, &[text("big")], Some((60, 50)));
    assert_eq!(stop_of(&mut k, &id), stopped("max-tokens"));
    assert!(lp(&mut k, &id).get("turn-tokens").is_none());
    k.say("alice", &id, "k2", MORE).unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    assert_eq!(next.turn, turn + 1);
    k.toolset_described(
        "alice",
        &id,
        next.turn,
        vec![tool("notes_a"), tool("notes_b"), tool("notes_c")],
    )
    .unwrap();
    driven_reply(&mut k, &id, next.turn, &[text("small")], Some((60, 30)));
    assert_eq!(stop_of(&mut k, &id), Stop::Completed);
}

#[test]
fn ac6_a_retry_and_an_ask_inside_the_turn_keep_the_counters() {
    // `notes_c` is not allowed: it asks.
    let mut k = kernel(r#","max-turns":9,"max-tool-errors":5"#);
    let (id, turn) = driven_start(&mut k);
    k.attach("alice", &id, 0).unwrap();
    driven_reply(&mut k, &id, turn, &[call("c1", "notes_a")], Some((10, 5)));
    k.tool_calls_ready("alice", &id, turn).unwrap();
    driven_tool_end(&mut k, &id, turn, "c1", false);
    let l = lp(&mut k, &id);
    assert_eq!(
        (l["turn-steps"].clone(), l["tool-errors-in-a-row"].clone()),
        (json!(1), json!(1))
    );
    // The second request fails once and is retried.
    k.drive_openai_head("alice", &id, turn, 503, "application/json")
        .unwrap();
    k.drive_openai_end("alice", &id, turn, None).unwrap();
    assert_eq!(lp(&mut k, &id)["turn-steps"], 1);
    k.host.now += 1_000;
    assert!(matches!(
        k.drive_openai_end("alice", &id, turn, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    // Then it asks.
    driven_reply(&mut k, &id, turn, &[call("c2", "notes_c")], Some((10, 5)));
    assert_eq!(lp(&mut k, &id)["state"], "waiting");
    let l = lp(&mut k, &id);
    assert_eq!(
        (l["turn-steps"].clone(), l["tool-errors-in-a-row"].clone()),
        (json!(2), json!(1))
    );
    k.answer("alice", &id, "a1", "c2", r#"{"allow":true}"#)
        .unwrap();
    let l = lp(&mut k, &id);
    assert_eq!(
        (l["turn-steps"].clone(), l["tool-errors-in-a-row"].clone()),
        (json!(2), json!(1))
    );
}

// ---- AC7, AC8: Claude

const CP: &str = r#"{"backend":"claude","model":"sonnet","tools":["Read"],"allow":["Read(**)"]}"#;
const IDLE: &str = r#"{"type":"system","subtype":"session_state_changed","state":"idle"}"#;

#[test]
fn s424_11_claude_drive_maps_native_step_limit_to_model_steps() {
    let mut st = MemState::new();
    st.put("profile/p", CP.as_bytes().to_vec()).unwrap();
    crate::fixture_access::put(&mut st, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    let mut k = Kernel::new(
        st,
        FakeHost {
            generation: 1,
            now: 1000,
            ..FakeHost::default()
        },
    );
    let id = k.start("alice", "drive", "p", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    let mut a = ClaudeAdapter::new();
    for raw in [result("error_max_turns", ""), IDLE.into()] {
        for out in a.line(raw.as_bytes(), k.host.now) {
            k.drive_claude_event("alice", &id, turn, ProviderEvent::Out(out))
                .unwrap();
        }
    }
    assert_eq!(stop_of(&mut k, &id), stopped("model-steps"));
}

#[test]
fn s424_11_claude_stop_rejects_late_event_and_preserves_next_input() {
    let mut st = MemState::new();
    st.put("profile/p", CP.as_bytes().to_vec()).unwrap();
    crate::fixture_access::put(&mut st, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    let mut k = Kernel::new(
        st,
        FakeHost {
            generation: 1,
            now: 1000,
            ..FakeHost::default()
        },
    );
    let id = k.start("alice", "drive", "p", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.say("alice", &id, "next", MORE).unwrap();
    k.drive_end("alice", &id, turn, DriveOutcome::Interrupted)
        .unwrap();
    let mut a = ClaudeAdapter::new();
    let out = a.line(result("success", "").as_bytes(), 1000).remove(0);
    assert_eq!(
        k.drive_claude_event("alice", &id, turn, ProviderEvent::Out(out))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(stop_of(&mut k, &id), Stop::Interrupted);
    assert_eq!(k.drive_begin("alice", &id).unwrap().turn, turn + 1);
}

fn result(subtype: &str, extra: &str) -> String {
    format!(
        r#"{{"type":"result","subtype":"{subtype}","is_error":false,"duration_ms":1,"duration_api_ms":1,"num_turns":1,"session_id":"s","total_cost_usd":0,"usage":{{"input_tokens":1,"output_tokens":1}}{extra}}}"#
    )
}

const ONE_MODEL: &str = r#","model_usage_since_last_result":{"claude-sonnet":{"inputTokens":3,"outputTokens":52,"cacheReadInputTokens":14000,"cacheCreationInputTokens":120,"contextWindow":200000}}"#;

fn claude() -> (K, String, String, String) {
    let mut st = MemState::new();
    st.put("profile/p", CP.as_bytes().to_vec()).unwrap();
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
    let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
    let Attached::Live { stream: o } = k.attach("alice", &id, 0).unwrap().value else {
        panic!("not live");
    };
    k.drive_begin("alice", &id).unwrap();
    let t = id.clone();
    (k, id, t, o)
}

fn pushes(k: &K, o: &str) -> Vec<Value> {
    k.host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::Push { stream, value } if stream == o => {
                Some(value["_meta"]["watane"].clone())
            }
            _ => None,
        })
        .filter(|w| w["type"] == "usage")
        .collect()
}

fn feed(k: &mut K, t: &str, from: u64, raw: &[&str]) {
    let mut adapter = ClaudeAdapter::new();
    for (i, line) in raw.iter().enumerate() {
        for out in adapter.line(line.as_bytes(), from + i as u64) {
            k.provider(t, ProviderEvent::Out(out)).unwrap();
        }
    }
}

#[test]
fn ac7_error_max_turns_then_idle_ends_the_turn_stopped_max_turns() {
    let (mut k, id, t, o) = claude();
    feed(&mut k, &t, 1, &[&result("error_max_turns", ""), IDLE]);
    assert_eq!(stop_of(&mut k, &id), stopped("model-steps")); // AGT-F-36: Claude's native cap maps to the shared terminal code
    let live: Vec<Value> = k
        .host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::Push { stream, value } if *stream == o => {
                Some(value["_meta"]["watane"].clone())
            }
            _ => None,
        })
        .collect();
    assert!(live.iter().any(|w| w["type"] == "turn"
        && w["state"]["stop"] == json!({"kind":"stopped","limit":"model-steps"})));
    let page = k.read("alice", &id, 0, None, 256).unwrap();
    assert!(page
        .entries
        .iter()
        .any(|e| e.contains(r#""kind":"turn""#) && e.contains("model-steps")));
}

#[test]
fn ac7_a_success_result_still_completes() {
    let (mut k, id, t, _) = claude();
    feed(&mut k, &t, 1, &[&result("success", ""), IDLE]);
    assert_eq!(stop_of(&mut k, &id), Stop::Completed);
}

#[test]
fn ac9_claude_result_reports_turn_token_total() {
    let (mut k, id, t, _) = claude();
    let counted = result("success", "").replace(
        r#""output_tokens":1"#,
        r#""output_tokens":2,"cache_read_input_tokens":3,"cache_creation_input_tokens":4"#,
    );
    feed(&mut k, &t, 1, &[&counted, IDLE]);
    let page = k.read("alice", &id, 0, None, 256).unwrap();
    assert!(
        page.entries
            .iter()
            .any(|e| { e.contains("\"kind\":\"turn\"") && e.contains("\"tokens\":10}") }),
        "AGT-F-36 Claude total includes input, output and both cache counts: {:?}",
        page.entries
    );
}

#[test]
fn ac9_claude_idle_before_result_reports_turn_token_total() {
    let (mut k, id, t, _) = claude();
    let counted = result("success", "").replace(r#""output_tokens":1"#, r#""output_tokens":7"#);
    feed(&mut k, &t, 1, &[IDLE, &counted]);
    let page = k.read("alice", &id, 0, None, 256).unwrap();
    assert!(
        page.entries
            .iter()
            .any(|e| { e.contains("\"kind\":\"turn\"") && e.contains("\"tokens\":8}") }),
        "AGT-F-36 idle before result must keep this turn's total: {:?}",
        page.entries
    );
}

#[test]
fn ac9_idle_before_result_never_reuses_previous_turn_total() {
    let (mut k, id, t, _) = claude();
    let mut adapter = ClaudeAdapter::new();
    let first = result("success", "").replace(r#""input_tokens":1"#, r#""input_tokens":40"#);
    for (i, raw) in [first.as_str(), IDLE].iter().enumerate() {
        for out in adapter.line(raw.as_bytes(), 1 + i as u64) {
            k.provider(&t, ProviderEvent::Out(out)).unwrap();
        }
    }
    k.say("alice", &id, "k2", MORE).unwrap();
    k.drive_begin("alice", &id).unwrap();
    let second =
        result("success", "").replace(r#","usage":{"input_tokens":1,"output_tokens":1}"#, "");
    for (i, raw) in [IDLE, second.as_str()].iter().enumerate() {
        for out in adapter.line(raw.as_bytes(), 3 + i as u64) {
            k.provider(&t, ProviderEvent::Out(out)).unwrap();
        }
    }
    let page = k.read("alice", &id, 0, None, 256).unwrap();
    assert_eq!(
        page.entries
            .iter()
            .filter(|e| e.contains("\"tokens\":41}"))
            .count(),
        1,
        "AGT-F-36 the second turn must not carry the first turn's total: {:?}",
        page.entries
    );
    let completed: Vec<serde_json::Value> = page
        .entries
        .iter()
        .map(|e| serde_json::from_str(e).unwrap())
        .filter(|e: &serde_json::Value| {
            e["kind"] == "turn" && e["body"]["stop"]["kind"] == "completed"
        })
        .collect();
    assert_eq!(
        completed.len(),
        2,
        "AGT-F-36 both turns complete: {:?}",
        page.entries
    );
    assert!(
        completed[1]["body"].get("tokens").is_none(),
        "AGT-F-36 the second turn has no borrowed tokens"
    );
}

#[test]
fn ac7_the_late_result_of_an_interrupted_turn_does_not_end_the_replacement() {
    let (mut k, id, t, o) = claude();
    let old = rec(&mut k, &id).drive_turn;
    k.say("alice", &id, "next", MORE).unwrap();
    k.drive_end("alice", &id, old, DriveOutcome::Interrupted)
        .unwrap();
    let mut adapter = ClaudeAdapter::new();
    for raw in [
        result("error_max_turns", ONE_MODEL).replace("\"input_tokens\":1", "\"input_tokens\":90"),
        IDLE.into(),
    ] {
        for out in adapter.line(raw.as_bytes(), 1000) {
            assert_eq!(
                k.drive_claude_event("alice", &id, old, ProviderEvent::Out(out))
                    .unwrap_err()
                    .code(),
                "busy"
            );
        }
    }
    let next = k.drive_begin("alice", &id).unwrap();
    assert_eq!(next.turn, old + 1);
    assert!(
        rec(&mut k, &id).turn.is_active(),
        "{:?}",
        rec(&mut k, &id).turn
    );
    assert!(pushes(&k, &o).is_empty(), "a late result gives no meter");
    feed(&mut k, &t, 4, &[&result("success", ""), IDLE]);
    assert_eq!(stop_of(&mut k, &id), Stop::Completed);
    let page = k.read("alice", &id, 0, None, 256).unwrap();
    assert!(
        page.entries.iter().any(|e| e.contains("\"tokens\":2}")),
        "AGT-F-36 replacement turn must use its own usage: {:?}",
        page.entries
    );
    assert!(!page.entries.iter().any(|e| e.contains("\"tokens\":91}")));
}

#[test]
fn ac8_one_step_of_one_model_pushes_the_context_sample() {
    let (mut k, id, t, o) = claude();
    feed(&mut k, &t, 1, &[&result("success", ONE_MODEL), IDLE]);
    assert_eq!(
        pushes(&k, &o),
        [json!({"type":"usage","context-used":14123,"context-window":200000})] // AGT-F-44 Claude context use and window
    );
    // A later attach replays the current sample after the queue item.
    let Attached::Live { stream: o2 } = k.attach("alice", &id, 0).unwrap().value else {
        panic!("not live");
    };
    assert_eq!(
        pushes(&k, &o2),
        [json!({"type":"usage","context-used":14123,"context-window":200000})]
    );
}

#[test]
fn ac8_any_other_result_pushes_the_clear_and_attach_replays_nothing() {
    let clear = json!({"type":"usage","context-used":null,"context-window":null});
    let two = r#","model_usage_since_last_result":{"a":{"inputTokens":1,"contextWindow":10},"b":{"inputTokens":1,"contextWindow":10}}"#;
    let zero = r#","model_usage_since_last_result":{"a":{"inputTokens":1,"contextWindow":0}}"#;
    let multi = ONE_MODEL;
    for (case, line) in [
        ("none", result("success", "")),
        ("two models", result("success", two)),
        ("zero window", result("success", zero)),
        (
            "two steps",
            result("success", multi).replace(r#""num_turns":1"#, r#""num_turns":2"#),
        ),
    ] {
        let (mut k, id, t, o) = claude();
        feed(&mut k, &t, 1, &[&line, IDLE]);
        assert_eq!(pushes(&k, &o), vec![clear.clone()], "{case}");
        let Attached::Live { stream: o2 } = k.attach("alice", &id, 0).unwrap().value else {
            panic!("not live");
        };
        assert!(pushes(&k, &o2).is_empty(), "{case}");
    }
}

#[test]
fn ac8_a_later_turn_without_a_sample_clears_the_earlier_one() {
    let (mut k, id, t, o) = claude();
    feed(&mut k, &t, 1, &[&result("success", ONE_MODEL), IDLE]);
    k.say("alice", &id, "k2", MORE).unwrap();
    k.drive_begin("alice", &id).unwrap();
    feed(&mut k, &t, 3, &[&result("success", ""), IDLE]);
    let p = pushes(&k, &o);
    assert_eq!(p.len(), 2);
    assert_eq!(p[1]["context-used"], Value::Null);
    let Attached::Live { stream: o2 } = k.attach("alice", &id, 0).unwrap().value else {
        panic!("not live");
    };
    assert!(pushes(&k, &o2).is_empty());
}

#[test]
fn ac7_the_adapter_reports_the_limit_with_the_idle() {
    let mut a = ClaudeAdapter::new();
    let out = a.line(result("error_max_turns", "").as_bytes(), 1);
    assert!(!out[0].idle && out[0].limit.is_none());
    let out = a.line(IDLE.as_bytes(), 2);
    assert!(out[0].idle);
    assert_eq!(out[0].limit.as_deref(), Some("model-steps"));
    // The next turn starts clean.
    let out = a.line(result("success", "").as_bytes(), 3);
    assert!(out[0].limit.is_none());
}

/// S134 r1 F1.8: a loop saved by a build before stage F has no limits in its policy; when it is
/// next loaded the profile's caps are compiled in, so the turn in flight and later turns stop.
#[test]
fn r1_f1_8_a_loop_saved_before_stage_f_gets_the_profiles_limits() {
    let mut k = kernel(r#","max-tokens":100"#);
    let (id, turn) = driven_start(&mut k);
    // Rewrite the loop as an earlier build saved it: no caps, no marker.
    let key = format!("loop/{id}");
    let mut v: Value = serde_json::from_slice(&k.state.get(&key).unwrap()).unwrap();
    let o = v.as_object_mut().unwrap();
    o.remove("limits-compiled");
    let p = o["policy"].as_object_mut().expect("the policy");
    assert!(p.remove("max-tokens").is_some(), "the cap is in the policy");
    assert!(v.get("limits-compiled").is_none());
    k.state.put(&key, serde_json::to_vec(&v).unwrap()).unwrap();
    // The turn in flight stops at the cap.
    driven_reply(&mut k, &id, turn, &[text("big")], Some((60, 50)));
    assert_eq!(stop_of(&mut k, &id), stopped("max-tokens"));
    assert_eq!(lp(&mut k, &id)["limits-compiled"], true);
}

#[test]
fn legacy_record_without_digest_keeps_profile_caps() {
    let mut k = kernel(r#", "max-tokens":100"#);
    let (id, turn) = driven_start(&mut k);
    let key = format!("loop/{id}");
    let mut v: Value = serde_json::from_slice(&k.state.get(&key).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("limits-compiled");
    v["policy"].as_object_mut().unwrap().remove("max-tokens");
    k.state.put(&key, serde_json::to_vec(&v).unwrap()).unwrap();
    let key = format!("session/{id}");
    let mut v: Value = serde_json::from_slice(&k.state.get(&key).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("profile-digest");
    k.state.put(&key, serde_json::to_vec(&v).unwrap()).unwrap();
    driven_reply(&mut k, &id, turn, &[text("big")], Some((60, 50)));
    assert_eq!(stop_of(&mut k, &id), stopped("max-tokens"));
}

#[test]
fn changed_profile_ends_openai_step_refused() {
    let mut k = kernel(r#", "max-tokens":100"#);
    let (id, turn) = driven_start(&mut k);
    let key = format!("loop/{id}");
    let mut v: Value = serde_json::from_slice(&k.state.get(&key).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("limits-compiled");
    v["policy"].as_object_mut().unwrap().remove("max-tokens");
    k.state.put(&key, serde_json::to_vec(&v).unwrap()).unwrap();
    k.state
        .put(
            "profile/o",
            br#"{"backend":"openai","model":"gpt-5","max-tokens":200}"#.to_vec(),
        )
        .unwrap();
    // The first driven response transition notices the pinned profile changed and closes
    // the turn before any response body is accepted.
    let next = k
        .drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    assert!(matches!(
        next.value,
        Some(agent_kernel::openai::OpenAiNext::Done)
    ));
    assert_eq!(
        stop_of(&mut k, &id),
        Stop::Failed {
            error: "refused".into(),
            cause: Some("changed since the participant allowed it".into())
        }
    );
}
