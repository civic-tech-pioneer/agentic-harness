//! S40-4: the OpenAI loop's tool calls (TECHNICAL 9.5 `waiting` and `tools`, 9.6, 6): the toolsets
//! opened at the first request, the broker's decisions, asks, jobs within the job slots, restart,
//! interrupt and cancel.

use agent_kernel::active::Slots;
use agent_kernel::*;
use serde_json::{json, Value};

type K = Kernel<MemState, FakeHost>;

const IN: &str = r#"[{"type":"text","text":"hi"}]"#;

fn profile(extra: &str) -> String {
    format!(
        r#"{{"backend":"openai","model":"gpt-5","system-prompt":{{"replace":"x"}},"toolsets":["notes"]{extra}}}"#
    )
}

fn tool(name: &str, parallel: bool, idempotent: bool) -> Tool {
    Tool {
        name: name.into(),
        description: format!("does {name}"),
        input_schema: r#"{"type":"object","properties":{"q":{"type":"string"}}}"#.into(),
        parallel,
        idempotent,
    }
}

/// A kernel with the profile `o` and the tools the host describes.
fn kernel_with(profile_json: &str, tools: Vec<Tool>) -> K {
    let mut st = MemState::new();
    st.put("profile/o", profile_json.as_bytes().to_vec())
        .unwrap();
    for who in ["alice", "bob", "carol"] {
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
        tools,
        ..FakeHost::default()
    };
    Kernel::new(st, host)
}

/// `allow: ["notes_*"]` over the tools `notes_a` (parallel) and `notes_b`.
fn kernel() -> K {
    kernel_with(
        &profile(r#","allow":["notes_*"]"#),
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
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

fn item_done(item: &Value) -> Vec<u8> {
    json!({"type":"response.output_item.done","output_index":0,"item":item})
        .to_string()
        .into_bytes()
}

fn completed(output: &[Value]) -> Vec<u8> {
    json!({"type":"response.completed","response":{"id":"r","usage":{"input_tokens":10,"output_tokens":5},"output":output}})
        .to_string()
        .into_bytes()
}

fn call_of(id: &str, name: &str, args: &str) -> Value {
    json!({"type":"function_call","id":"fc","call_id":id,"name":name,"arguments":args})
}

#[test]
fn ac1_driven_toolset_describe_precedes_request_and_checks_collision() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let intent = k.drive_begin("alice", &id).unwrap();
    assert!(intent.request.is_none());
    assert_eq!(
        k.toolset_begin("alice", &id, intent.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    assert!(k
        .host
        .calls
        .iter()
        .all(|c| !matches!(c, HostCall::ToolsOpen { .. } | HostCall::HttpsStart { .. })));
    let next = k
        .toolset_described("alice", &id, intent.turn, vec![tool("notes_a", true, true)])
        .unwrap();
    assert!(matches!(
        next.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
}

#[test]
fn ac2_driven_tool_call_is_broker_admitted_and_ends_once() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, turn, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        turn,
        &completed(&[call_of("c1", "notes_a", r#"{"q":"one"}"#)]),
    )
    .unwrap();
    let intents = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(intents.value.len(), 1);
    assert_eq!(intents.value[0].key, format!("{id}/c1"));
    assert_eq!(slots(&mut k).job, 1);
    let next = k
        .tool_call_end("alice", &id, turn, "c1", Ok("{}".into()))
        .unwrap();
    assert!(matches!(
        next.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    assert_eq!(slots(&mut k).job, 0);
    assert_eq!(
        k.tool_call_end("alice", &id, turn, "c1", Ok("{}".into()))
            .unwrap_err()
            .code(),
        "busy"
    );
}

#[test]
fn ac3_driven_cancel_rejects_late_tool_result() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, turn, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        turn,
        &completed(&[call_of("c1", "notes_a", "{}")]),
    )
    .unwrap();
    k.tool_calls_ready("alice", &id, turn).unwrap();
    k.cancel("alice", &id).unwrap();
    assert_eq!(slots(&mut k).job, 0);
    assert_eq!(
        k.tool_call_end("alice", &id, turn, "c1", Ok("{}".into()))
            .unwrap_err()
            .code(),
        "busy"
    );
}

#[test]
fn ac2_driven_profile_denial_and_typed_failure_keep_one_output_each() {
    let mut k = kernel_with(
        &profile(r#", "allow":["notes_*"], "deny":["notes_b"]"#),
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    );
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        turn,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        turn,
        &completed(&[call_of("a", "notes_a", "{}"), call_of("b", "notes_b", "{}")]),
    )
    .unwrap();
    let intents = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(
        intents
            .value
            .iter()
            .map(|x| x.call_id.as_str())
            .collect::<Vec<_>>(),
        ["a"]
    );
    k.tool_call_end(
        "alice",
        &id,
        turn,
        "a",
        Err(agent_kernel::openai::tools::ToolFailure {
            code: "permission-denied".into(),
            message: "blocked".into(),
        }),
    )
    .unwrap();
    let wire = lp(&mut k, &id);
    assert_eq!(
        wire["next"], 5,
        "input, response and two distinct call outputs"
    );
    let stored = k
        .state
        .entries()
        .map(|(_, v)| String::from_utf8_lossy(v).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(stored.contains("permission-denied: blocked"));
    assert!(stored.contains("denied by the profile"));
    assert_eq!(slots(&mut k).job, 0);
}

#[test]
fn ac1_driven_active_builtin_name_collision_refuses_description() {
    let mut k = kernel_with(
        &profile(r#", "delegates":["o"], "allow":["task"]"#),
        vec![tool("task", true, false)],
    );
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    let err = k
        .toolset_described("alice", &id, turn, vec![tool("task", true, false)])
        .unwrap_err();
    assert!(err.to_string().contains("collides"), "{err:?}");
    assert!(k
        .host
        .calls
        .iter()
        .all(|c| !matches!(c, HostCall::ToolsOpen { .. } | HostCall::HttpsStart { .. })));
}

#[test]
fn agt_f_26_toolset_consent_refusal_prevents_any_call() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    let progress = k.toolset_progress("alice", &id, turn, "notes").unwrap();
    assert!(progress
        .pushes
        .iter()
        .any(|p| p.value["state"]["activity"]["what"] == "notes"));
    let ended = k
        .toolset_failed("alice", &id, turn, "consent-refused(notes)")
        .unwrap();
    assert_eq!(ended.value, Some(agent_kernel::openai::OpenAiNext::Done));
    assert!(matches!(rec(&mut k, &id).turn,
        Turn::Idle { stop: Stop::Failed { ref error, .. }, .. } if error == "consent-refused(notes)"));
    assert_eq!(slots(&mut k).request, 0);
    assert_eq!(
        k.toolset_described("alice", &id, turn, vec![tool("notes_a", true, true)])
            .unwrap_err()
            .code(),
        "busy"
    );
    assert!(k
        .host
        .calls
        .iter()
        .all(|c| !matches!(c, HostCall::ToolsCall { .. } | HostCall::HttpsStart { .. })));
}

#[test]
fn ac3_driven_restart_reissues_only_idempotent_call_under_same_key() {
    let mut k = kernel();
    let id = k.start("alice", "drive", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        turn,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        turn,
        &completed(&[call_of("a", "notes_a", "{}"), call_of("b", "notes_b", "{}")]),
    )
    .unwrap();
    assert_eq!(
        k.tool_calls_ready("alice", &id, turn).unwrap().value.len(),
        2
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    assert_eq!(lp(&mut k, &id)["calls"].as_array().unwrap().len(), 1);
    assert_eq!(lp(&mut k, &id)["calls"][0]["item"]["call_id"], "a");
    k.say("alice", &id, "next", IN).unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    k.toolset_described(
        "alice",
        &id,
        next.turn,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    let reissued = k.tool_calls_ready("alice", &id, next.turn).unwrap();
    assert_eq!(reissued.value.len(), 1);
    assert_eq!(reissued.value[0].key, format!("{id}/a"));
    let continuation = k
        .tool_call_end("alice", &id, next.turn, "a", Ok("7".into()))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = continuation.value else {
        panic!("expected model continuation")
    };
    let output = outputs(&serde_json::from_str::<Value>(&request).unwrap());
    assert_eq!(
        output,
        [("b".into(), "aborted".into()), ("a".into(), "7".into()),]
    );
    assert!(k
        .host
        .calls
        .iter()
        .all(|c| !matches!(c, HostCall::ToolsCall { .. })));
}

/// Starts a session of `owner` on `o`, optionally attached, and answers its first request with
/// `calls`, as `output` of `response.completed`.
fn session_with_calls(k: &mut K, owner: &str, key: &str, calls: &[Value]) -> String {
    session_with_driven_calls(k, owner, key, calls).0
}

fn session_with_driven_calls(k: &mut K, owner: &str, key: &str, calls: &[Value]) -> (String, u64) {
    let id = k.start(owner, key, "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin(owner, &id).unwrap().turn;
    k.toolset_described(
        owner,
        &id,
        turn,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head(owner, &id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(owner, &id, turn, &completed(calls))
        .unwrap();
    (id, turn)
}

fn attached(k: &mut K, owner: &str, id: &str) {
    k.attach(owner, id, 0).unwrap();
}

fn calls_of(k: &K) -> Vec<(String, String, String, String)> {
    k.host
        .calls
        .iter()
        .filter_map(|c| match c {
            HostCall::ToolsCall {
                handle,
                key,
                tool,
                args,
            } => Some((handle.clone(), key.clone(), tool.clone(), args.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn validator_withdraw_firing_starts_no_toolset_call() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=8)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let (a, a_claim) = session_with_driven_calls(&mut k, "alice", "k", &calls);
    assert_eq!(
        k.tool_calls_ready("alice", &a, a_claim)
            .unwrap()
            .value
            .len(),
        8
    );
    let (b, b_claim) = session_with_driven_calls(&mut k, "bob", "k", &calls);
    assert_eq!(
        k.tool_calls_ready("bob", &b, b_claim).unwrap().value.len(),
        8
    );
    let (c, c_claim) = session_with_driven_calls(&mut k, "carol", "k", &calls);
    assert_eq!(
        k.tool_calls_ready("carol", &c, c_claim)
            .unwrap()
            .value
            .len(),
        0,
        "carol waits for a job slot"
    );
    assert_eq!(slots(&mut k).job, 16);
    k.state
        .put(
            "withdrawing",
            br#"[{"client":"alice","profiles":[{"name":"o","below":1000}]}]"#.to_vec(),
        )
        .unwrap();
    k.host.calls.clear();
    k.timer("withdraw");
    assert!(!rec(&mut k, &a).turn.is_active());
    assert!(
        calls_of(&k).is_empty(),
        "the withdraw timer made no toolset call"
    );
    assert!(
        starts(&k).is_empty(),
        "the withdraw timer made no model request"
    );
    assert_eq!(
        slots(&mut k).job,
        8,
        "the withdrawn owner's jobs release their slots"
    );
    k.read("bob", &b, 0, None, 10).unwrap();
    k.drain_owed();
    assert!(
        calls_of(&k).is_empty(),
        "another owner's call starts no tool work"
    );
    let carol = k.tool_calls_ready("carol", &c, c_claim).unwrap().value;
    assert_eq!(carol.len(), 8, "carol's own drive uses the released slots");
    assert_eq!(slots(&mut k).job, 16);
}

fn outputs(req: &Value) -> Vec<(String, String)> {
    body_of(req)["input"]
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

fn turn(k: &mut K, id: &str) -> Turn {
    rec(k, id).turn
}

fn read_all(k: &mut K, owner: &str, id: &str) -> Vec<Value> {
    let page = k.read(owner, id, 0, None, 1000).unwrap();
    page.entries
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn entries(k: &mut K, owner: &str, id: &str, kind: &str) -> Vec<Value> {
    read_all(k, owner, id)
        .into_iter()
        .filter(|e| e["kind"] == kind)
        .collect()
}

// ---- AC1: the toolsets

#[test]
fn agt_f_26_ac1_first_request_describes_only_approved_toolsets() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let intent = k.drive_begin("alice", &id).unwrap();
    assert!(intent.request.is_none());
    assert_eq!(
        k.toolset_begin("alice", &id, intent.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    let first = k
        .toolset_described(
            "alice",
            &id,
            intent.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(first)) = first.value else {
        panic!("expected model request")
    };
    assert!(k.host.calls.iter().all(|c| !matches!(
        c,
        HostCall::ToolsOpen { .. } | HostCall::ToolsDescribe { .. } | HostCall::HttpsStart { .. }
    )));
    assert_eq!(rec(&mut k, &id).handle, None);
    let b = body_of(&serde_json::from_str::<Value>(&first).unwrap());
    assert_eq!(
        b["tools"],
        json!([
            {"type":"function","name":"notes_a","description":"does notes_a",
             "parameters":{"type":"object","properties":{"q":{"type":"string"}}},"strict":false},
            {"type":"function","name":"notes_b","description":"does notes_b",
             "parameters":{"type":"object","properties":{"q":{"type":"string"}}},"strict":false},
        ])
    );
    let first_body = serde_json::from_str::<Value>(&first).unwrap()["body"]
        .as_str()
        .unwrap()
        .to_string();
    let tools_bytes = |body: &str| {
        let a = body.find("\"tools\":").unwrap();
        let z = body.find(",\"tool_choice\"").unwrap();
        body[a..z].to_string()
    };
    // The same bytes in every later request, and nothing opened again.
    k.drive_openai_head("alice", &id, intent.turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        intent.turn,
        &completed(&[call_of("c1", "notes_a", "{}")]),
    )
    .unwrap();
    let calls = k.tool_calls_ready("alice", &id, intent.turn).unwrap();
    assert_eq!(calls.value.len(), 1);
    let next = k
        .tool_call_end("alice", &id, intent.turn, "c1", Ok("1".into()))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    let next_body = serde_json::from_str::<Value>(&next).unwrap()["body"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(tools_bytes(&next_body), tools_bytes(&first_body));
    assert!(starts(&k).is_empty());
}

#[test]
fn ac1_a_profile_with_no_toolsets_opens_nothing_and_sends_no_tools() {
    let mut k = kernel_with(
        r#"{"backend":"openai","model":"gpt-5"}"#,
        vec![tool("notes_a", true, true)],
    );
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let intent = k.drive_begin("alice", &id).unwrap();
    assert_eq!(k.toolset_begin("alice", &id, intent.turn).unwrap(), None);
    assert!(!k.host.calls.iter().any(|c| matches!(
        c,
        HostCall::ToolsOpen { .. } | HostCall::ToolsDescribe { .. }
    )));
    let b = body_of(&serde_json::from_str::<Value>(intent.request.as_deref().unwrap()).unwrap());
    assert!(b.get("tools").is_none());
    assert_eq!(rec(&mut k, &id).handle, None);
}

#[test]
fn s138_ac3_a_front_mods_retry_cannot_open_or_describe_tools() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_failed("alice", &id, claim, "consent-pending(waiting)")
        .unwrap();
    assert_eq!(lp(&mut k, &id)["state"], "retrying");
    k.host.firing_origin = Some("front".into());
    k.host.now += 1_000;
    k.host.calls.clear();

    k.timer(&format!("s/{id}"));

    assert!(starts(&k).is_empty());
    assert_eq!(k.host.next_handle, 0);
    assert!(!k.host.calls.iter().any(|c| matches!(
        c,
        HostCall::ToolsOpen { .. } | HostCall::ToolsDescribe { .. } | HostCall::ToolsCall { .. }
    )));
    assert!(rec(&mut k, &id).deadlines.is_empty());
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Idle { stop: Stop::Failed { error, .. }, .. } if error.contains("authority")
    ));
}

#[test]
fn s138_ac3_a_foreign_ask_expiry_never_reaches_the_tool_or_model() {
    let (mut k, id) = asking();
    let requests = starts(&k).len();
    k.host.now += 600_000;
    k.host.firing_origin = Some("bob".into());
    k.host.calls.clear();

    k.timer(&format!("s/{id}"));

    assert!(rec(&mut k, &id).open.is_empty());
    assert!(rec(&mut k, &id).deadlines.is_empty());
    assert!(
        starts(&k).is_empty(),
        "{requests} requests preceded the firing"
    );
    assert!(calls_of(&k).is_empty());
    let asks = entries(&mut k, "alice", &id, "ask");
    assert_eq!(asks[1]["body"]["decision"]["reason"], "timer-origin");
}

#[test]
fn s138_a_page_owned_toolset_retries_its_first_describe() {
    let mut k = kernel();
    crate::fixture_access::put(&mut k.state, "access/page", br#"["o"]"#.to_vec()).unwrap();
    let id = k.start("page", "page", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("page", &id).unwrap().turn;
    k.toolset_failed("page", &id, claim, "opening toolset")
        .unwrap();
    assert!(starts(&k).is_empty());
    k.arm_page_origin();
    k.host.firing_origin = Some("published/kernel".into());
    k.timer("page-origin");

    k.host.now += 1_000;
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("page", &id, claim, None).unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let described = k
        .toolset_described(
            "page",
            &id,
            claim,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected a page-owned request after retry");
    };
    assert_eq!(
        body_of(&serde_json::from_str::<Value>(&request).unwrap())["tools"][0]["name"],
        "notes_a"
    );
    assert!(starts(&k).is_empty(), "the page driver sends the request");
    assert_eq!(
        k.host.next_handle, 0,
        "native code holds no host tool handle"
    );
}

#[test]
fn ac1_waits_for_a_just_opened_toolset_to_commit_before_describing_it() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let first = k.drive_begin("alice", &id).unwrap();
    assert_eq!(
        k.toolset_begin("alice", &id, first.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    let waiting = k
        .toolset_failed("alice", &id, first.turn, "opening toolset")
        .unwrap();
    assert!(matches!(
        waiting.value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    ));
    assert!(starts(&k).is_empty());
    assert_eq!(lp(&mut k, &id)["state"], "retrying");
    assert!(lp(&mut k, &id).get("consent").is_none());
    assert_eq!(k.host.next_handle, 0, "native code never opens host tools");
    assert!(k.host.calls.iter().any(|call| matches!(
        call, HostCall::TimerAfter { id: timer, delay_ms: 1_000 } if *timer == format!("s/{id}")
    )));

    k.host.now += 1_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("alice", &id, first.turn, None).unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    assert_eq!(
        k.toolset_begin("alice", &id, first.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    let described = k
        .toolset_described(
            "alice",
            &id,
            first.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected the model request after tool description");
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(body_of(&request)["tools"][0]["name"], "notes_a");
    assert!(starts(&k).is_empty(), "the owner driver sends the request");
}

#[test]
fn retry_describe_failure_replaces_the_toolset_opening_reason() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_failed("alice", &id, claim, "opening toolset")
        .unwrap();
    assert_eq!(lp(&mut k, &id)["last-error"], "opening toolset");

    k.host.now += 1_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    k.toolset_failed("alice", &id, claim, "unknown-handle")
        .unwrap();
    assert_eq!(lp(&mut k, &id)["last-error"], "unknown-handle");
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    assert!(starts(&k).is_empty());
    assert_eq!(k.host.next_handle, 0, "native code never opens host tools");
}

#[test]
fn ac1_consent_pending_shows_the_consent_and_retries_with_the_backoff() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    attached(&mut k, "alice", &id);
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    let progress = k
        .toolset_progress("alice", &id, claim, "Let Notes' agents call: notes?")
        .unwrap();
    assert!(progress.pushes.iter().any(|p| p.value["state"]["activity"]
        == json!({"kind":"consent","what":"Let Notes' agents call: notes?"})));
    let wait = k
        .toolset_failed(
            "alice",
            &id,
            claim,
            "consent-pending(Let Notes' agents call: notes?)",
        )
        .unwrap();
    assert!(
        matches!(
            wait.value,
            Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
        ),
        "{wait:?}, turn={:?}",
        turn(&mut k, &id)
    );
    assert!(starts(&k).is_empty());
    assert_eq!(lp(&mut k, &id)["state"], "retrying");
    assert_eq!(lp(&mut k, &id)["attempt"], 1);
    assert_eq!(lp(&mut k, &id)["consent"], "Let Notes' agents call: notes?");
    let r = rec(&mut k, &id);
    assert_eq!(r.deadlines.len(), 2);
    assert!(r
        .deadlines
        .iter()
        .any(|d| d.what == "retry" && d.at == 1_001_000));
    assert!(r
        .deadlines
        .iter()
        .any(|d| { d.what == "turn-deadline" && d.at == 1_000_000 + k.limits.turn_deadline_ms }));
    assert!(matches!(r.turn, Turn::Running { .. }));
    // The turn pushed to the attached page shows the consent as its activity, and a page that
    // attaches meanwhile sees it too.
    k.host.calls.clear();
    k.attach("alice", &id, 0).unwrap();
    let shown = k.host.calls.iter().any(|c| {
        matches!(c, HostCall::Push { value, .. }
            if value["_meta"]["watane"]["type"] == "turn"
                && value["_meta"]["watane"]["state"]["activity"]
                    == json!({"kind":"consent","what":"Let Notes' agents call: notes?"}))
    });
    assert!(shown);
    // The consent is held: the retry sends the request, the activity clears.
    k.host.now += 1000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    assert_eq!(
        k.toolset_begin("alice", &id, claim).unwrap(),
        Some(vec!["notes".into()])
    );
    let described = k
        .toolset_described(
            "alice",
            &id,
            claim,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected a request after consent and description");
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(body_of(&request)["tools"][0]["name"], "notes_a");
    assert!(starts(&k).is_empty(), "the owner driver sends the request");
    assert_eq!(lp(&mut k, &id)["state"], "driving");
    assert!(lp(&mut k, &id).get("consent").is_none());
    assert_eq!(rec(&mut k, &id).handle, None, "no host handle is durable");
}

#[test]
fn ac1_a_consent_that_stays_pending_backs_off_as_a_request_does() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let first = k.drive_begin("alice", &id).unwrap();
    let first_wait = k
        .toolset_failed("alice", &id, first.turn, "consent-pending(x)")
        .unwrap();
    assert!(matches!(
        first_wait.value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    ));
    for want in [1u64, 2, 4] {
        let r = rec(&mut k, &id);
        let retry = r.deadlines.iter().find(|d| d.what == "retry").unwrap();
        assert_eq!(retry.at - k.host.now, want * 1000);
        k.host.now = retry.at;
        k.host.firing_origin = Some("alice".into());
        k.timer(&format!("s/{id}"));
        let resumed = k.drive_openai_end("alice", &id, first.turn, None).unwrap();
        assert_eq!(
            resumed.value,
            Some(agent_kernel::openai::OpenAiNext::AwaitTools)
        );
        assert_eq!(
            k.toolset_begin("alice", &id, first.turn).unwrap(),
            Some(vec!["notes".into()])
        );
        let again = k
            .toolset_failed("alice", &id, first.turn, "consent-pending(x)")
            .unwrap();
        assert!(matches!(
            again.value,
            Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
        ));
    }
    assert!(starts(&k).is_empty());
}

#[test]
fn ac1_a_consent_refused_or_not_granted_ends_the_turn_failed() {
    for e in [
        "consent-refused(Let Notes' agents call: notes?)",
        "not-granted",
    ] {
        let mut k = kernel();
        let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
        let claim = k.drive_begin("alice", &id).unwrap().turn;
        k.toolset_failed("alice", &id, claim, e).unwrap();
        assert!(starts(&k).is_empty());
        match turn(&mut k, &id) {
            Turn::Idle {
                stop: Stop::Failed { error, .. },
                ..
            } => assert_eq!(error, e),
            t => panic!("{t:?}"),
        }
        assert_eq!(lp(&mut k, &id)["state"], "idle");
    }
}

// ---- AC2: the broker

#[test]
fn ac2_an_allowed_call_runs_at_once_a_denied_one_runs_nothing() {
    let mut k = kernel_with(
        &profile(r#","allow":["notes_*"],"deny":["notes_b"]"#),
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    );
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        turn,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        turn,
        &completed(&[
            call_of("c1", "notes_a", r#"{"q":"x"}"#),
            call_of("c2", "notes_b", "{}"),
        ]),
    )
    .unwrap();
    let ran = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(ran.value.len(), 1);
    assert_eq!(ran.value[0].key, format!("{id}/c1"));
    assert_eq!(ran.value[0].tool, "notes_a");
    assert_eq!(ran.value[0].args, r#"{"q":"x"}"#);
    assert_eq!(lp(&mut k, &id)["state"], "tools");
    assert_eq!(slots(&mut k).job, 1);
    let next = k
        .tool_call_end("alice", &id, turn, "c1", Ok(r#""done""#.into()))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    let next: Value = serde_json::from_str(&next).unwrap();
    assert_eq!(
        outputs(&next),
        [
            (
                "c2".to_string(),
                r#"{"error":"denied by the profile"}"#.to_string()
            ),
            ("c1".to_string(), r#""done""#.to_string()),
        ]
    );
    assert!(calls_of(&k).is_empty());
}

#[test]
fn ac2_a_call_no_rule_names_asks_the_owner() {
    let mut k = kernel_with(
        &profile(r#","allow":["notes_a"]"#),
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    );
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    attached(&mut k, "alice", &id);
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        claim,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(&[
            call_of("c1", "notes_a", "{}"),
            call_of("c2", "notes_b", r#"{"q":"y"}"#),
        ]),
    )
    .unwrap();
    // The allowed call waits for the step's asks.
    assert!(k
        .tool_calls_ready("alice", &id, claim)
        .unwrap()
        .value
        .is_empty());
    assert_eq!(lp(&mut k, &id)["state"], "waiting");
    let r = rec(&mut k, &id);
    assert_eq!(
        r.turn,
        Turn::Waiting {
            asks: vec!["c2".into()],
            expires_at: Some(1_000_000 + 600_000)
        }
    );
    assert_eq!(r.open.len(), 1);
    assert_eq!(r.open[0].kind, "ask");
    assert_eq!(r.open[0].call, "c2");
    assert_eq!(r.open[0].expires_at, Some(1_600_000));
    assert!(r
        .deadlines
        .iter()
        .any(|d| d.what == "ask c2" && d.at == 1_600_000));
    let ask = &entries(&mut k, "alice", &id, "ask")[0];
    assert_eq!(ask["body"]["toolCallId"], "c2");
    assert_eq!(ask["body"]["input"], json!({"q":"y"}));
    assert_eq!(ask["body"]["expires-at"], 1_600_000);
    assert!(ask["body"].get("reach").is_none());
}

#[test]
fn ac2_the_profiles_ask_expiry_sets_the_deadline() {
    let mut k = kernel_with(
        &profile(r#","ask-expiry":30"#),
        vec![tool("notes_a", true, true)],
    );
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    attached(&mut k, "alice", &id);
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, claim, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(&[call_of("c1", "notes_a", "{}")]),
    )
    .unwrap();
    assert_eq!(rec(&mut k, &id).open[0].expires_at, Some(1_030_000));
}

#[test]
fn ac2_dont_ask_denies_what_no_rule_allows() {
    let mut k = kernel_with(
        &profile(r#","mode":"dont-ask","allow":["notes_a"]"#),
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    );
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    attached(&mut k, "alice", &id);
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        turn,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    let next = k
        .drive_openai_event(
            "alice",
            &id,
            turn,
            &completed(&[call_of("c2", "notes_b", "{}")]),
        )
        .unwrap();
    assert!(rec(&mut k, &id).open.is_empty());
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap()),
        [(
            "c2".to_string(),
            r#"{"error":"denied by the profile"}"#.to_string()
        )]
    );
}

#[test]
fn ac2_no_live_owner_stream_denies_at_once() {
    let mut k = kernel_with(&profile(""), vec![tool("notes_a", true, true)]);
    let (id, response) = automatic_denial_response(&mut k, "alice", false);
    assert!(rec(&mut k, &id).open.is_empty());
    assert_eq!(
        outputs(&response),
        [(
            "c1".to_string(),
            r#"{"error":"denied: no-owner"}"#.to_string()
        )]
    );
    let asks = entries(&mut k, "alice", &id, "ask");
    assert_eq!(asks.len(), 2);
    assert_eq!(
        asks[1]["body"]["decision"],
        json!({"outcome":"deny","by":"kernel","reason":"no-owner"})
    );
}

#[test]
fn ac2_an_agent_owner_is_denied_at_once() {
    let mut k = kernel_with(&profile(""), vec![tool("notes_a", true, true)]);
    crate::fixture_access::put(&mut k.state, "access/agent:h1", br#"["o"]"#.to_vec()).unwrap();
    let (id, response) = automatic_denial_response(&mut k, "agent:h1", false);
    assert!(rec(&mut k, &id).open.is_empty());
    assert_eq!(outputs(&response)[0].1, r#"{"error":"denied: no-owner"}"#);
    assert!(calls_of(&k).is_empty());
}

#[test]
fn ac2_an_ask_expiry_of_zero_denies_at_once_as_expired() {
    let mut k = kernel_with(
        &profile(r#","ask-expiry":0"#),
        vec![tool("notes_a", true, true)],
    );
    let (id, response) = automatic_denial_response(&mut k, "alice", true);
    let r = rec(&mut k, &id);
    assert!(r.open.is_empty());
    assert_eq!(
        r.deadlines,
        [Deadline {
            what: "turn-deadline".into(),
            at: k.host.now + k.limits.turn_deadline_ms
        }]
    );
    assert_eq!(outputs(&response)[0].1, r#"{"error":"denied: expired"}"#);
    let asks = entries(&mut k, "alice", &id, "ask");
    assert_eq!(asks[1]["body"]["decision"]["reason"], "expired");
    assert_eq!(asks[1]["body"]["decision"]["by"], "kernel");
}

fn automatic_denial_response(k: &mut K, owner: &str, with_stream: bool) -> (String, Value) {
    let id = k.start(owner, "k", "o", "{}", IN).unwrap().value;
    if with_stream {
        attached(k, owner, &id);
    }
    let turn = k.drive_begin(owner, &id).unwrap().turn;
    k.toolset_described(owner, &id, turn, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head(owner, &id, turn, 200, "text/event-stream")
        .unwrap();
    let next = k
        .drive_openai_event(
            owner,
            &id,
            turn,
            &completed(&[call_of("c1", "notes_a", "{}")]),
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = next.value else {
        panic!("expected model continuation")
    };
    assert!(calls_of(k).is_empty());
    (id, serde_json::from_str(&request).unwrap())
}

// ---- AC3: answers and deadlines

/// A session with an ask on `c1` (notes_a) and an allowed `c2` (notes_b).
fn asking() -> (K, String) {
    let (k, id, _) = asking_driven();
    (k, id)
}

fn asking_driven() -> (K, String, u64) {
    let mut k = kernel_with(
        &profile(r#", "allow":["notes_b"]"#),
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    );
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    attached(&mut k, "alice", &id);
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        turn,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head("alice", &id, turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        turn,
        &completed(&[
            call_of("c1", "notes_a", r#"{"q":"z"}"#),
            call_of("c2", "notes_b", "{}"),
        ]),
    )
    .unwrap();
    (k, id, turn)
}

#[test]
fn ac3_allow_runs_the_call_and_starts_the_step_s_jobs() {
    let (mut k, id, turn) = asking_driven();
    k.answer("alice", &id, "a1", "c1", r#"{"allow":true}"#)
        .unwrap();
    let ran = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(
        ran.value
            .iter()
            .map(|c| c.tool.as_str())
            .collect::<Vec<_>>(),
        ["notes_a", "notes_b"]
    );
    assert_eq!(lp(&mut k, &id)["state"], "tools");
    let r = rec(&mut k, &id);
    assert!(r.open.is_empty());
    assert_eq!(
        r.deadlines,
        [Deadline {
            what: "turn-deadline".into(),
            at: k.host.now + k.limits.turn_deadline_ms
        }]
    );
    assert!(matches!(r.turn, Turn::Running { .. }));
    let asks = entries(&mut k, "alice", &id, "ask");
    assert_eq!(asks.len(), 2);
    assert_eq!(
        asks[1]["body"]["decision"],
        json!({"outcome":"allow","by":"owner"})
    );
}

#[test]
fn ac3_deny_gives_the_reason_as_the_output() {
    let (mut k, id, turn) = asking_driven();
    k.answer("alice", &id, "a1", "c1", r#"{"deny":true,"reason":"r"}"#)
        .unwrap();
    // Only the allowed call ran.
    let intents = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(intents.value.len(), 1);
    assert_eq!(intents.value[0].call_id, "c2");
    let next = k
        .tool_call_end("alice", &id, turn, "c2", Ok("7".into()))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap()),
        [
            ("c1".to_string(), r#"{"error":"denied: r"}"#.to_string()),
            ("c2".to_string(), "7".to_string()),
        ]
    );
    let asks = entries(&mut k, "alice", &id, "ask");
    assert_eq!(
        asks[1]["body"]["decision"],
        json!({"outcome":"deny","by":"owner","reason":"r"})
    );
}

#[test]
fn ac3_a_session_allow_is_refused_and_a_second_answer_too() {
    let (mut k, id) = asking();
    let e = k
        .answer(
            "alice",
            &id,
            "a1",
            "c1",
            r#"{"allow":true,"for":"session"}"#,
        )
        .unwrap_err();
    match e {
        KernelError::Refused(r) => assert_eq!(r[0].field, "decision"),
        e => panic!("{e:?}"),
    }
    // The ask stays open.
    assert_eq!(rec(&mut k, &id).open.len(), 1);
    k.answer("alice", &id, "a2", "c1", r#"{"allow":true}"#)
        .unwrap();
    let e = k
        .answer("alice", &id, "a3", "c1", r#"{"deny":true}"#)
        .unwrap_err();
    match e {
        KernelError::Refused(r) => assert_eq!(r[0].field, "ask"),
        e => panic!("{e:?}"),
    }
}

#[test]
fn ac3_the_deadline_denies_the_ask_as_expired() {
    let (mut k, id) = asking();
    let turn = rec(&mut k, &id).drive_turn;
    k.host.now += 600_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    assert!(rec(&mut k, &id).open.is_empty());
    let ready = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(ready.value.len(), 1);
    assert_eq!(ready.value[0].call_id, "c2");
    let next = k
        .tool_call_end("alice", &id, turn, "c2", Ok("1".into()))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap())[0],
        (
            "c1".to_string(),
            r#"{"error":"denied: expired"}"#.to_string()
        )
    );
    let asks = entries(&mut k, "alice", &id, "ask");
    assert_eq!(
        asks[1]["body"]["decision"],
        json!({"outcome":"deny","by":"kernel","reason":"expired"})
    );
}

#[test]
fn ac3_an_answer_after_the_expiry_is_refused() {
    let (mut k, id) = asking();
    k.host.now += 600_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    assert!(k
        .answer("alice", &id, "a1", "c1", r#"{"allow":true}"#)
        .is_err());
}

#[test]
fn ac3_the_step_waits_for_every_ask() {
    let mut k = kernel_with(&profile(""), vec![tool("notes_a", true, true)]);
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    attached(&mut k, "alice", &id);
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, claim, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(&[
            call_of("c1", "notes_a", "{}"),
            call_of("c2", "notes_a", "{}"),
        ]),
    )
    .unwrap();
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Waiting { ref asks, .. } if asks == &["c1", "c2"]
    ));
    k.answer("alice", &id, "a1", "c1", r#"{"allow":true}"#)
        .unwrap();
    assert!(k
        .tool_calls_ready("alice", &id, claim)
        .unwrap()
        .value
        .is_empty());
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Waiting { ref asks, .. } if asks == &["c2"]
    ));
    k.answer("alice", &id, "a2", "c2", r#"{"allow":true}"#)
        .unwrap();
    assert_eq!(
        k.tool_calls_ready("alice", &id, claim).unwrap().value.len(),
        2
    );
}

// ---- AC4: jobs

#[test]
fn agt_f_26_ac4_each_tool_call_has_its_own_effect_key_and_output() {
    let mut k = kernel();
    let (id, claim) = session_with_driven_calls(
        &mut k,
        "alice",
        "k",
        &[
            call_of("c1", "notes_a", "{}"),
            call_of("c2", "notes_b", "{}"),
        ],
    );
    attached(&mut k, "alice", &id);
    let intents = k.tool_calls_ready("alice", &id, claim).unwrap();
    assert_eq!(intents.value.len(), 2);
    assert_eq!(intents.value[0].key, format!("{id}/c1"));
    assert_eq!(intents.value[1].key, format!("{id}/c2")); // AGT-F-26 distinct per-call effect keys
    assert!(calls_of(&k).is_empty());
    k.tool_call_end("alice", &id, claim, "c1", Ok(r#"{"n":1}"#.into()))
        .unwrap();
    assert!(starts(&k).is_empty());
    let next = k
        .tool_call_end(
            "alice",
            &id,
            claim,
            "c2",
            Err(agent_kernel::openai::tools::ToolFailure {
                code: "unknown-tool".into(),
                message: "no such tool".into(),
            }),
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap()),
        [
            ("c1".to_string(), r#"{"n":1}"#.to_string()),
            (
                "c2".to_string(),
                r#"{"error":"unknown-tool: no such tool"}"#.to_string()
            ),
        ]
    );
    // The owner sees the tool calls complete and fail.
    let tools = entries(&mut k, "alice", &id, "tool");
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0]["body"]["toolCallId"], "c1");
    assert_eq!(tools[0]["body"]["status"], "completed");
    assert_eq!(tools[1]["body"]["status"], "failed");
    // Both committed results released their reserved job slots.
    assert_eq!(slots(&mut k).job, 0);
    assert_eq!(
        rec(&mut k, &id).streams.len(),
        1,
        "only the attached owner stream remains"
    );
}

#[test]
fn ac4_a_job_that_ends_with_no_item_is_aborted() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, claim, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(&[call_of("c1", "notes_a", "{}")]),
    )
    .unwrap();
    assert_eq!(
        k.tool_calls_ready("alice", &id, claim).unwrap().value.len(),
        1
    );
    let next = k
        .tool_call_end(
            "alice",
            &id,
            claim,
            "c1",
            Err(agent_kernel::openai::tools::ToolFailure {
                code: "aborted".into(),
                message: "".into(),
            }),
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap()),
        [("c1".to_string(), "aborted".to_string())]
    );
    assert_eq!(slots(&mut k).job, 0);
}

#[test]
fn ac4_the_turn_counts_its_calls() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, claim, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(&[
            call_of("c1", "notes_a", "{}"),
            call_of("c2", "notes_a", "{}"),
        ]),
    )
    .unwrap();
    let intents = k.tool_calls_ready("alice", &id, claim).unwrap().value;
    assert_eq!(intents.len(), 2);
    k.tool_call_end("alice", &id, claim, "c1", Ok("1".into()))
        .unwrap();
    k.tool_call_end("alice", &id, claim, "c2", Ok("1".into()))
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("alice", &id, claim, &completed(&[
        json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"ok"}]})])).unwrap();
    match turn(&mut k, &id) {
        Turn::Idle {
            stop: Stop::Completed,
            tools,
            ..
        } => assert_eq!(tools, Some(2)),
        t => panic!("{t:?}"),
    }
}

#[test]
fn ac4_a_tool_the_host_does_not_describe_is_not_run() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, claim, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    let next = k
        .drive_openai_event(
            "alice",
            &id,
            claim,
            &completed(&[call_of("c1", "nope", "{}")]),
        )
        .unwrap();
    assert!(k
        .tool_calls_ready("alice", &id, claim)
        .unwrap()
        .value
        .is_empty());
    assert!(calls_of(&k).is_empty());
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap()),
        [("c1".to_string(), r#"{"error":"unknown tool"}"#.to_string())]
    );
    assert_eq!(lp(&mut k, &id)["state"], "driving");
}

// ---- AC5, AC6: slots

#[test]
fn ac5_thirty_three_parallel_calls_run_in_waves_of_eight() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=33)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        claim,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("alice", &id, claim, &completed(&calls))
        .unwrap();
    let mut open = k.tool_calls_ready("alice", &id, claim).unwrap().value;
    assert_eq!(open.len(), 8); // AGT-F-55 calls run in turns
    assert_eq!(slots(&mut k).job, 8);
    // Another session's model request still starts.
    let bob = k.start("bob", "k", "o", "{}", IN).unwrap().value;
    let bob_turn = k.drive_begin("bob", &bob).unwrap().turn;
    assert!(matches!(
        k.toolset_described("bob", &bob, bob_turn, vec![tool("notes_a", true, true)])
            .unwrap()
            .value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    let mut done = 0;
    let mut order = Vec::new();
    let mut continuation = None;
    while !open.is_empty() {
        assert!(open.len() <= 8);
        let call = open.remove(0);
        order.push(call.key.clone());
        let next = k
            .tool_call_end("alice", &id, claim, &call.call_id, Ok(done.to_string()))
            .unwrap();
        if matches!(
            next.value,
            Some(agent_kernel::openai::OpenAiNext::Request(_))
        ) {
            continuation = next.value;
        }
        done += 1;
        assert!(slots(&mut k).job <= 8);
        if done < 33 {
            open.extend(k.tool_calls_ready("alice", &id, claim).unwrap().value);
        }
        assert!(open.len() <= 8, "{} open", open.len());
    }
    assert_eq!(done, 33);
    // Started in call order.
    let want: Vec<String> = (1..=33).map(|n| format!("{id}/c{n}")).collect();
    assert_eq!(order, want); // AGT-F-55 each exactly once
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = continuation else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap()).len(),
        33
    );
    assert_eq!(slots(&mut k).job, 0);
}

#[test]
fn ac5_a_tool_that_is_not_parallel_runs_the_calls_one_after_another() {
    let mut k = kernel_with(
        &profile(r#","allow":["notes_*"]"#),
        vec![tool("notes_a", true, true), tool("notes_b", false, false)],
    );
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        claim,
        vec![tool("notes_a", true, true), tool("notes_b", false, false)],
    )
    .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(&[
            call_of("c1", "notes_a", "{}"),
            call_of("c2", "notes_b", "{}"),
            call_of("c3", "notes_a", "{}"),
        ]),
    )
    .unwrap();
    let mut continuation = None;
    for n in 1..=3 {
        let intents = k.tool_calls_ready("alice", &id, claim).unwrap();
        assert_eq!(intents.value.len(), 1, "one at a time");
        assert_eq!(intents.value[0].call_id, format!("c{n}"));
        assert_eq!(slots(&mut k).job, 1);
        let next = k
            .tool_call_end("alice", &id, claim, &format!("c{n}"), Ok(n.to_string()))
            .unwrap();
        if n == 3 {
            continuation = next.value;
        }
    }
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = continuation else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap()).len(),
        3
    );
    assert_eq!(slots(&mut k).job, 0);
}

#[test]
fn ac6_one_owner_holds_at_most_eight_job_slots_another_owner_still_starts() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=8)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let (a1, ta1) = session_with_driven_calls(&mut k, "alice", "k1", &calls);
    let (a2, ta2) = session_with_driven_calls(&mut k, "alice", "k2", &calls);
    let (b, tb) = session_with_driven_calls(&mut k, "bob", "k1", &calls);
    let first = k.tool_calls_ready("alice", &a1, ta1).unwrap();
    assert_eq!(first.value.len(), 8);
    assert!(k
        .tool_calls_ready("alice", &a2, ta2)
        .unwrap()
        .value
        .is_empty());
    assert_eq!(k.tool_calls_ready("bob", &b, tb).unwrap().value.len(), 8);
    assert_eq!(slots(&mut k).job, 16);
    // Alice's second live drive waits; a job of her first frees its owner slot.
    assert_eq!(lp(&mut k, &a2)["state"], "tools");
    k.tool_call_end("alice", &a1, ta1, "c1", Ok("1".into()))
        .unwrap();
    assert_eq!(
        k.tool_calls_ready("alice", &a2, ta2).unwrap().value.len(),
        1
    );
    assert_eq!(slots(&mut k).job, 16);
}

#[test]
fn ac6_the_kernel_s_sixteen_job_slots_hold_for_a_third_owner() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=8)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let (a, ta) = session_with_driven_calls(&mut k, "alice", "k", &calls);
    let (b, tb) = session_with_driven_calls(&mut k, "bob", "k", &calls);
    let (c, tc) = session_with_driven_calls(&mut k, "carol", "k", &calls);
    assert_eq!(k.tool_calls_ready("alice", &a, ta).unwrap().value.len(), 8);
    assert_eq!(k.tool_calls_ready("bob", &b, tb).unwrap().value.len(), 8);
    assert!(k
        .tool_calls_ready("carol", &c, tc)
        .unwrap()
        .value
        .is_empty());
    k.tool_call_end("alice", &a, ta, "c1", Ok("1".into()))
        .unwrap();
    assert_eq!(k.tool_calls_ready("carol", &c, tc).unwrap().value.len(), 1);
    assert_eq!(slots(&mut k).job, 16);
}

#[test]
fn ac3_review_f1_2_second_drive_end_awaits_tools_after_answer() {
    let (mut k, id, turn) = asking_driven();
    assert!(k
        .tool_calls_ready("alice", &id, turn)
        .unwrap()
        .value
        .is_empty());
    assert!(matches!(
        k.drive_openai_end("alice", &id, turn, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    ));
    assert_eq!(lp(&mut k, &id)["state"], "waiting");
    k.answer("alice", &id, "review-answer", "c1", r#"{"allow":true}"#)
        .unwrap();
    assert_eq!(
        k.drive_openai_end("alice", &id, turn, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let ready = k.tool_calls_ready("alice", &id, turn).unwrap();
    assert_eq!(ready.value.len(), 2);
    assert_eq!(slots(&mut k).job, 2);
}

#[test]
fn ac2_drive_openai_end_with_no_earlier_tool_call_waits_for_ask() {
    let (mut k, id, turn) = asking_driven();
    let expected = k.host.now + 50;
    assert!(matches!(
        k.drive_openai_end("alice", &id, turn, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(at)) if at == expected
    ));
    assert_eq!(lp(&mut k, &id)["state"], "waiting");
    assert_eq!(slots(&mut k).job, 0);
}

#[test]
fn review_f1_2_a_shared_job_slot_waits_and_resumes_after_release() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=8)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let (a, ta) = session_with_driven_calls(&mut k, "alice", "review-a", &calls);
    let (b, tb) = session_with_driven_calls(&mut k, "bob", "review-b", &calls);
    let (c, tc) = session_with_driven_calls(
        &mut k,
        "carol",
        "review-c",
        &[call_of("waiting", "notes_a", "{}")],
    );
    assert_eq!(k.tool_calls_ready("alice", &a, ta).unwrap().value.len(), 8);
    assert_eq!(k.tool_calls_ready("bob", &b, tb).unwrap().value.len(), 8);
    assert!(k
        .tool_calls_ready("carol", &c, tc)
        .unwrap()
        .value
        .is_empty());
    assert!(matches!(
        k.drive_openai_end("carol", &c, tc, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    ));
    assert_eq!(slots(&mut k).job, 16);
    k.tool_call_end("alice", &a, ta, "c1", Ok("done".into()))
        .unwrap();
    let resumed = k.tool_calls_ready("carol", &c, tc).unwrap();
    assert_eq!(resumed.value.len(), 1);
    assert_eq!(resumed.value[0].call_id, "waiting");
    assert_eq!(slots(&mut k).job, 16);
}

#[test]
fn review_f1_2_waiting_job_sessions_keep_fifo_order() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=8)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let (a, ta) = session_with_driven_calls(&mut k, "alice", "fifo-a", &calls);
    let (b, tb) = session_with_driven_calls(&mut k, "bob", "fifo-b", &calls);
    let (c, tc) = session_with_driven_calls(
        &mut k,
        "carol",
        "fifo-c",
        &[call_of("older", "notes_a", "{}")],
    );
    let (d, td) = session_with_driven_calls(
        &mut k,
        "carol",
        "fifo-d",
        &[call_of("newer", "notes_a", "{}")],
    );
    assert_eq!(k.tool_calls_ready("alice", &a, ta).unwrap().value.len(), 8);
    assert_eq!(k.tool_calls_ready("bob", &b, tb).unwrap().value.len(), 8);
    assert!(k
        .tool_calls_ready("carol", &c, tc)
        .unwrap()
        .value
        .is_empty());
    assert!(k
        .tool_calls_ready("carol", &d, td)
        .unwrap()
        .value
        .is_empty());
    k.tool_call_end("alice", &a, ta, "c1", Ok("one".into()))
        .unwrap();
    assert!(matches!(
        k.drive_openai_end("carol", &d, td, None).unwrap().value,
        Some(agent_kernel::openai::OpenAiNext::WaitUntil(_))
    )); // #291 P2.5: a newer drive waits while an older eligible job is queued
    assert!(k
        .tool_calls_ready("carol", &d, td)
        .unwrap()
        .value
        .is_empty());
    assert_eq!(
        k.tool_calls_ready("carol", &c, tc).unwrap().value[0].call_id,
        "older"
    );
    k.tool_call_end("bob", &b, tb, "c1", Ok("two".into()))
        .unwrap();
    assert_eq!(
        k.tool_calls_ready("carol", &d, td).unwrap().value[0].call_id,
        "newer"
    );
}

// ---- AC7: restart

#[test]
fn review_r2_reissue_into_a_toolset_without_the_tool_sends_unknown_tool() {
    let mut k = kernel();
    let (id, first) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("a", "notes_a", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &id, first).unwrap().value.len(),
        1
    );

    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"go on"}]"#)
        .unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    assert_eq!(
        k.toolset_begin("alice", &id, next.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    assert_eq!(
        k.toolset_described("alice", &id, next.turn, vec![tool("notes_b", true, false)])
            .unwrap()
            .value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    assert!(k
        .tool_calls_ready("alice", &id, next.turn)
        .unwrap()
        .value
        .is_empty());

    let resumed = k.drive_openai_end("alice", &id, next.turn, None).unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = resumed.value else {
        panic!("expected a request containing the unknown-tool output: {resumed:?}");
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(
        outputs(&request),
        [("a".to_string(), r#"{"error":"unknown tool"}"#.to_string())]
    );
}

/// 9.5 "After a restart", case 22 (S180-1 AC1, AC2): the restart step aborts the open job of a
/// tool that is not `idempotent` and keeps the idempotent one, owed, with no host call; the turn
/// becomes `unknown` with no request. The owner's `say` reopens the toolset and runs the kept job
/// again under its key, in her call; its output, the abort and then her input go in one request.
#[test]
fn ac7_a_restart_reissues_the_idempotent_job_and_aborts_the_other() {
    let mut k = kernel();
    let (id, claim) = session_with_driven_calls(
        &mut k,
        "alice",
        "k",
        &[
            call_of("c1", "notes_a", "{}"),
            call_of("c2", "notes_b", "{}"),
        ],
    );
    assert_eq!(
        k.tool_calls_ready("alice", &id, claim).unwrap().value.len(),
        2
    );
    k.host.generation = 2;
    let from = k.host.calls.len();
    k.read("alice", &id, 0, None, 10).unwrap();
    assert_eq!(
        tools_effects_from(&k, from),
        [],
        "the step makes no toolset call"
    );
    assert_eq!(slots(&mut k).job, 0);
    assert!(starts(&k).is_empty(), "no request follows");
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    let kept = lp(&mut k, &id)["calls"].clone();
    assert_eq!(kept.as_array().unwrap().len(), 1, "{kept}");
    assert_eq!(kept[0]["st"], "reissue"); // AGT-F-27 only a call marked safe to repeat runs again
    assert_eq!(kept[0]["item"]["call_id"], "c1");
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"go on"}]"#)
        .unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    assert!(next.request.is_none(), "owed output precedes model request");
    assert_eq!(
        k.toolset_begin("alice", &id, next.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    let described = k
        .toolset_described(
            "alice",
            &id,
            next.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    assert_eq!(
        described.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let reissued = k.tool_calls_ready("alice", &id, next.turn).unwrap();
    assert_eq!(reissued.value.len(), 1, "c1 runs again");
    assert_eq!(
        reissued.value[0].key,
        format!("{id}/c1"),
        "under its original key"
    );
    assert!(starts(&k).is_empty(), "no request before the job ends");
    assert_eq!(lp(&mut k, &id)["state"], "tools");
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
    let continued = k
        .tool_call_end("alice", &id, next.turn, "c1", Ok(r#""again""#.into()))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = continued.value else {
        panic!("expected continuation")
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    let mut outs = outputs(&request);
    outs.sort();
    assert_eq!(
        outs,
        [
            ("c1".to_string(), "\"again\"".to_string()),
            ("c2".to_string(), "aborted".to_string()),
        ]
    );
    let input = body_of(&request)["input"].as_array().unwrap().clone();
    assert!(
        input.last().unwrap().to_string().contains("go on"),
        "her input follows the outputs: {input:?}"
    );
}

/// The `agent-tools` calls made at or after `from`.
fn tools_effects_from(k: &K, from: usize) -> Vec<HostCall> {
    k.host.calls[from..]
        .iter()
        .filter(|c| {
            matches!(
                c,
                HostCall::ToolsOpen { .. }
                    | HostCall::ToolsDescribe { .. }
                    | HostCall::ToolsCall { .. }
            )
        })
        .cloned()
        .collect()
}

/// S180-1 AC3: a toolset just reopened is not used in the call that opened it; the job is sent at
/// the retry firing of the owner's origin, under its key.
#[test]
fn ac7_a_reissue_waits_for_the_reopened_handle_to_be_usable() {
    let mut k = kernel();
    let (id, first) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &id, first).unwrap().value.len(),
        1
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    k.say("alice", &id, "s1", IN).unwrap();
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_failed("alice", &id, claim, "opening toolset")
        .unwrap();
    assert!(
        calls_of(&k).is_empty(),
        "nothing is sent before a usable toolset"
    );
    assert_eq!(lp(&mut k, &id)["state"], "retrying");
    assert_eq!(lp(&mut k, &id)["last-error"], "opening toolset");
    k.host.now += 1_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let described = k
        .toolset_described(
            "alice",
            &id,
            claim,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    assert_eq!(
        described.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let calls = k.tool_calls_ready("alice", &id, claim).unwrap().value;
    assert_eq!(calls.len(), 1, "the owner's drive reissues it");
    assert_eq!(calls[0].key, format!("{id}/c1"));
    assert!(starts(&k).is_empty(), "the request waits for the output");
}

/// S180 r1 F1.1: when the reopened handle is not usable yet, the owner's input still waits for
/// the owed outputs: the request after the retry has every call's output before her input.
#[test]
fn r1_f1_1_the_input_follows_the_owed_outputs_after_an_opening_retry() {
    let mut k = kernel();
    let (id, first) = session_with_driven_calls(
        &mut k,
        "alice",
        "k",
        &[
            call_of("c1", "notes_a", "{}"),
            call_of("c2", "notes_b", "{}"),
        ],
    );
    assert_eq!(
        k.tool_calls_ready("alice", &id, first).unwrap().value.len(),
        2
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"go on"}]"#)
        .unwrap();
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_failed("alice", &id, claim, "opening toolset")
        .unwrap();
    k.host.now += 1_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let described = k
        .toolset_described(
            "alice",
            &id,
            claim,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    assert_eq!(
        described.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let jobs = k.tool_calls_ready("alice", &id, claim).unwrap().value;
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].key, format!("{id}/c1"));
    let next = k
        .tool_call_end("alice", &id, claim, "c1", Ok("\"again\"".into()))
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = next.value else {
        panic!("expected a request after owed output");
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    let input = body_of(&request)["input"].as_array().unwrap().clone();
    let at = |f: &dyn Fn(&Value) -> bool| input.iter().position(f).unwrap();
    let said = at(&|i| i.to_string().contains("go on"));
    for c in ["c1", "c2"] {
        let out = at(&|i| i["type"] == "function_call_output" && i["call_id"] == c);
        assert!(out < said, "{c}'s output precedes her input: {input:?}");
    }
    assert_eq!(said, input.len() - 1, "her input is last: {input:?}");
}

/// S180 r1 F1.2: an interrupt of a reissued turn discards the input that waited for its outputs;
/// the owner's next message is sent alone, not after the interrupted one.
#[test]
fn r1_f1_2_an_interrupt_discards_the_held_input() {
    let mut k = kernel();
    let (id, first) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &id, first).unwrap().value.len(),
        1
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"first"}]"#)
        .unwrap();
    let reissue = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            reissue.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    assert_eq!(
        described.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    assert_eq!(
        k.tool_calls_ready("alice", &id, reissue.turn)
            .unwrap()
            .value
            .len(),
        1,
        "the kept call runs again"
    );
    k.interrupt("alice", &id, None).unwrap();
    k.say("alice", &id, "s2", r#"[{"type":"text","text":"second"}]"#)
        .unwrap();
    let resumed = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            resumed.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected a fresh request after interrupt");
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    let body = body_of(&request).to_string();
    assert!(body.contains("second"), "{body}");
    assert!(
        !body.contains("first"),
        "the interrupted input is not sent: {body}"
    );
    assert!(starts(&k).is_empty(), "the owner driver sends the request");
}

/// S180 r1 F1.2: an interrupt with a replacement sends the replacement alone, its body and the
/// stored wire alike.
#[test]
fn r1_f1_2_an_interrupt_with_a_replacement_sends_it_alone() {
    let mut k = kernel();
    let (id, first) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &id, first).unwrap().value.len(),
        1
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"first"}]"#)
        .unwrap();
    k.interrupt("alice", &id, Some(r#"[{"type":"text","text":"second"}]"#))
        .unwrap();
    let resumed = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            resumed.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!(
            "expected a replacement request after interrupt: {described:?}, {}",
            lp(&mut k, &id)
        );
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    let body = body_of(&request).to_string();
    assert!(body.contains("second") && !body.contains("first"), "{body}");
    assert!(lp(&mut k, &id).get("held").is_none());
    assert!(starts(&k).is_empty(), "the owner driver sends the request");
}

/// S180 r2 F2.2: a turn that ends because the reopen failed discards the input it held; the
/// owner's next message is sent alone.
#[test]
fn r2_f2_2_a_failed_reopen_discards_the_held_input() {
    let mut k = kernel();
    let (id, first) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &id, first).unwrap().value.len(),
        1
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"first"}]"#)
        .unwrap();
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_failed("alice", &id, claim, "opening toolset")
        .unwrap();
    k.host.now += 1_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    k.toolset_failed("alice", &id, claim, "unknown-handle")
        .unwrap();
    assert!(
        !rec(&mut k, &id).turn.is_active(),
        "the failed reopen ends the turn"
    );
    k.say("alice", &id, "s2", r#"[{"type":"text","text":"second"}]"#)
        .unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            next.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!(
            "expected a fresh request after failed reopen: {described:?}, {}",
            lp(&mut k, &id)
        );
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    let body = body_of(&request).to_string();
    assert!(body.contains("second"), "{body}");
    assert!(
        !body.contains("first"),
        "the failed turn's input is not sent: {body}"
    );
}

/// S180-1 AC3: a retry firing of another origin runs nothing kept: the turn stops by the timer
/// origin rule, with no toolset call and no request.
#[test]
fn ac7_a_foreign_firing_never_reissues() {
    let mut k = kernel();
    let (id, first) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &id, first).unwrap().value.len(),
        1
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    k.say("alice", &id, "s1", IN).unwrap();
    k.host.now += 1_000;
    k.host.firing_origin = Some("bob".into());
    let from = k.host.calls.len();
    k.timer(&format!("s/{id}"));
    assert_eq!(
        tools_effects_from(&k, from),
        [],
        "no toolset call under bob"
    );
    assert!(starts(&k).is_empty(), "no request under bob");
    assert_eq!(k.drive_begin("bob", &id).unwrap_err().code(), "not-owner");
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    assert!(
        !rec(&mut k, &id).turn.is_active(),
        "a foreign firing cannot start a turn"
    );
    assert!(
        lp(&mut k, &id)["calls"]
            .as_array()
            .is_some_and(|c| c.len() == 1 && c[0]["st"] == "reissue"),
        "{}",
        lp(&mut k, &id)
    );
    k.say("alice", &id, "s2", IN).unwrap();
    let owner = k.drive_begin("alice", &id).unwrap();
    assert!(owner.request.is_none());
    let described = k
        .toolset_described(
            "alice",
            &id,
            owner.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    assert_eq!(
        described.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let kept = k.tool_calls_ready("alice", &id, owner.turn).unwrap().value;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].key, format!("{id}/c1"));
}

/// S180-1 AC4: pending idempotent calls are kept too and run again in call order within the
/// session's job slots.
#[test]
fn ac7_pending_idempotent_calls_are_reissued_in_order() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=10)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let (id, claim) = session_with_driven_calls(&mut k, "alice", "k", &calls);
    assert_eq!(
        k.tool_calls_ready("alice", &id, claim).unwrap().value.len(),
        8
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    assert_eq!(lp(&mut k, &id)["calls"].as_array().unwrap().len(), 10);
    k.say("alice", &id, "s1", IN).unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            next.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    assert_eq!(
        described.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let first = k.tool_calls_ready("alice", &id, next.turn).unwrap().value;
    let again: Vec<String> = first.iter().map(|c| c.key.clone()).collect();
    let want: Vec<String> = (1..=8).map(|n| format!("{id}/c{n}")).collect();
    assert_eq!(again, want, "the session's eight job slots, in call order");
    for call in first {
        k.tool_call_end("alice", &id, next.turn, &call.call_id, Ok("1".into()))
            .unwrap();
    }
    let last = k.tool_calls_ready("alice", &id, next.turn).unwrap().value;
    let tail: Vec<String> = last.iter().map(|c| c.key.clone()).collect();
    assert_eq!(tail, [format!("{id}/c9"), format!("{id}/c10")]);
    let mut request = None;
    for call in last {
        request = k
            .tool_call_end("alice", &id, next.turn, &call.call_id, Ok("1".into()))
            .unwrap()
            .value;
    }
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = request else {
        panic!("expected model request")
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(outputs(&request).len(), 10);
    assert!(outputs(&request).iter().all(|(_, o)| o == "1"));
}

/// S180-1 AC5: `interrupt`, `cancel` and `delete` of a session that owes calls abort them like
/// any open call: none is sent afterwards.
#[test]
fn ac7_owed_calls_end_with_interrupt_cancel_and_delete() {
    for how in ["interrupt", "cancel", "delete"] {
        let mut k = kernel();
        let (id, claim) =
            session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
        assert_eq!(
            k.tool_calls_ready("alice", &id, claim).unwrap().value.len(),
            1
        );
        k.host.generation = 2;
        k.read("alice", &id, 0, None, 10).unwrap();
        k.say("alice", &id, "s1", IN).unwrap();
        let next = k.drive_begin("alice", &id).unwrap();
        assert_eq!(
            k.toolset_described("alice", &id, next.turn, vec![tool("notes_a", true, true)])
                .unwrap()
                .value,
            Some(agent_kernel::openai::OpenAiNext::AwaitTools)
        );
        match how {
            "interrupt" => k.interrupt("alice", &id, None).map(|_| ()).unwrap(),
            "cancel" => k.cancel("alice", &id).map(|_| ()).unwrap(),
            _ => k.delete("alice", &id).map(|_| ()).unwrap(),
        }
        assert!(calls_of(&k).is_empty(), "{how}: nothing runs again");
        assert!(
            k.tool_calls_ready("alice", &id, next.turn).is_err(),
            "{how}: stopped drive cannot reissue"
        );
        if how != "delete" {
            assert!(
                lp(&mut k, &id)["calls"]
                    .as_array()
                    .is_none_or(|c| c.is_empty()),
                "{how}: {}",
                lp(&mut k, &id)
            );
        }
    }
}

/// S180-1 AC6: an idle session's toolset handle of an earlier boot is opened again at its next
/// `say`, in her call; in the same boot it is kept.
#[test]
fn ac7_a_handle_of_an_earlier_boot_is_reopened_at_the_next_request() {
    let mut k = kernel();
    let (id, _) = session_with_driven_calls(&mut k, "alice", "k", &[]);
    assert_eq!(
        rec(&mut k, &id).handle,
        None,
        "no host handle survives a drive"
    );
    k.say("alice", &id, "s1", IN).unwrap();
    let same_boot = k.drive_begin("alice", &id).unwrap();
    assert!(same_boot.request.is_none());
    assert_eq!(
        k.toolset_begin("alice", &id, same_boot.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    let described = k
        .toolset_described(
            "alice",
            &id,
            same_boot.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected a request with the current toolset");
    };
    assert_eq!(
        body_of(&serde_json::from_str::<Value>(&request).unwrap())["tools"][0]["name"],
        "notes_a"
    );
    k.drive_openai_head("alice", &id, same_boot.turn, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("alice", &id, same_boot.turn, &completed(&[]))
        .unwrap();
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    assert!(
        tools_effects(&k).is_empty(),
        "the restart step opens nothing"
    );
    k.say("alice", &id, "s2", IN).unwrap();
    let next_boot = k.drive_begin("alice", &id).unwrap();
    assert!(next_boot.request.is_none());
    assert_eq!(
        k.toolset_begin("alice", &id, next_boot.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    let described = k
        .toolset_described(
            "alice",
            &id,
            next_boot.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected a request with a newly described toolset");
    };
    assert_eq!(
        body_of(&serde_json::from_str::<Value>(&request).unwrap())["tools"][0]["name"],
        "notes_a"
    );
    assert_eq!(
        rec(&mut k, &id).handle,
        None,
        "the next boot cannot reuse a host handle"
    );
    assert_eq!(lp(&mut k, &id)["state"], "driving");
}

/// Pending calls are aborted too: starting them would call `agent-tools` on the old boot's
/// handle, under the origin of whatever call runs the step.
#[test]
fn ac7_a_restart_aborts_the_pending_calls_too() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=10)
        .map(|n| call_of(&format!("c{n}"), "notes_b", "{}"))
        .collect();
    let (id, claim) = session_with_driven_calls(&mut k, "alice", "k", &calls);
    assert_eq!(
        k.tool_calls_ready("alice", &id, claim).unwrap().value.len(),
        8
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    assert!(calls_of(&k).is_empty(), "the pending calls do not start");
    assert!(starts(&k).is_empty());
    k.say("alice", &id, "s1", IN).unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            next.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected model request")
    };
    let outs = outputs(&serde_json::from_str::<Value>(&request).unwrap());
    assert_eq!(outs.len(), 10);
    assert!(outs.iter().all(|o| o.1 == "aborted"));
}

#[test]
fn ac7_a_restart_with_every_job_aborted_is_unknown_and_sends_nothing() {
    let mut k = kernel();
    let (id, claim) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_b", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &id, claim).unwrap().value.len(),
        1
    );
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    assert!(starts(&k).is_empty(), "no request follows");
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    assert_eq!(slots(&mut k).job, 0);
    assert_eq!(slots(&mut k).request, 0);
}

/// A waiting turn is mid-turn too (the deputy's r4 ruling): the owner's read steps it to
/// `unknown`, its ask is closed, and a late answer to it is refused.
#[test]
fn ac7_a_waiting_session_is_stopped_by_a_restart_and_its_ask_closes() {
    let (mut k, id) = asking();
    k.host.generation = 2;
    // R6: `list` reports the turn the step will give before it runs.
    let listed = k.list("alice", None, 10).unwrap();
    assert!(listed[0].turn.contains("unknown"), "{}", listed[0].turn);
    let r = k.read("alice", &id, 0, None, 10);
    assert!(r.is_ok());
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    let r = rec(&mut k, &id);
    assert!(r.open.is_empty());
    assert!(r.deadlines.is_empty());
    assert!(k
        .answer("alice", &id, "a1", "c1", r#"{"allow":true}"#)
        .is_err());
    assert_eq!(lp(&mut k, &id)["state"], "idle");
}

// ---- AC8: interrupt and cancel

fn running_session_driven() -> (K, String, u64) {
    let mut k = kernel();
    let (id, turn) = session_with_driven_calls(
        &mut k,
        "alice",
        "k",
        &[
            call_of("c1", "notes_a", "{}"),
            call_of("c2", "notes_a", "{}"),
        ],
    );
    attached(&mut k, "alice", &id);
    assert_eq!(
        k.tool_calls_ready("alice", &id, turn).unwrap().value.len(),
        2
    );
    (k, id, turn)
}

#[test]
fn ac8_interrupt_cancels_the_jobs_and_aborts_the_calls() {
    let (mut k, id, claim) = running_session_driven();
    assert_eq!(slots(&mut k).job, 2);
    k.host.calls.clear();
    k.interrupt("alice", &id, None).unwrap();
    assert_eq!(
        k.tool_call_end("alice", &id, claim, "c1", Ok("late".into()))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert_eq!(slots(&mut k).job, 0);
    assert!(rec(&mut k, &id).streams.is_empty() || rec(&mut k, &id).streams.len() == 1);
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    // The wrapper owns the handle; the calls were answered `aborted` in the wire and shown failed.
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::ToolsClose { .. })));
    let tools = entries(&mut k, "alice", &id, "tool");
    assert_eq!(tools.len(), 2);
    assert!(tools.iter().all(|t| t["body"]["status"] == "failed"));
    // The next owner drive sends the history with the aborted outputs paired.
    k.say("alice", &id, "s1", IN).unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described("alice", &id, next.turn, vec![tool("notes_a", true, true)])
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected request")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&request).unwrap())
            .iter()
            .map(|o| o.1.as_str())
            .collect::<Vec<_>>(),
        ["aborted", "aborted"]
    );
}

#[test]
fn ac8_interrupt_while_waiting_denies_the_asks_by_the_kernel() {
    let (mut k, id) = asking();
    k.interrupt("alice", &id, None).unwrap();
    let r = rec(&mut k, &id);
    assert!(r.open.is_empty());
    assert!(r.deadlines.is_empty());
    assert!(matches!(
        r.turn,
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
    let asks = entries(&mut k, "alice", &id, "ask");
    assert_eq!(asks.len(), 2);
    assert_eq!(asks[1]["body"]["decision"]["by"], "kernel");
    assert_eq!(asks[1]["body"]["decision"]["outcome"], "deny");
    assert_eq!(lp(&mut k, &id)["state"], "idle");
}

#[test]
fn ac8_cancel_ends_jobs_closes_the_handle_and_delete_does_too() {
    let (mut k, id, claim) = running_session_driven();
    k.host.calls.clear();
    k.cancel("alice", &id).unwrap();
    assert_eq!(slots(&mut k).job, 0);
    assert_eq!(
        k.tool_call_end("alice", &id, claim, "c1", Ok("late".into()))
            .unwrap_err()
            .code(),
        "busy"
    );
    assert!(k
        .host
        .calls
        .iter()
        .all(|c| !matches!(c, HostCall::ToolsClose { .. })));
    assert!(matches!(
        turn(&mut k, &id),
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
    let (mut k, id, claim) = running_session_driven();
    k.host.calls.clear();
    k.delete("alice", &id).unwrap();
    assert_eq!(slots(&mut k).job, 0);
    assert!(k
        .host
        .calls
        .iter()
        .all(|c| !matches!(c, HostCall::ToolsClose { .. } | HostCall::ToolsCall { .. })));
    assert!(Record::load(&mut k.state, &id).is_none());
    assert_eq!(
        k.tool_call_end("alice", &id, claim, "c1", Ok("late".into()))
            .unwrap_err()
            .code(),
        "unknown-session"
    );
}

// ---- AC9, AC10

#[test]
fn ac9_calls_come_from_the_output_item_done_events_when_output_is_empty() {
    // dev 18.3: `ToolCalls(3)` is three `output_item.done` events, then `Completed`.
    let mut k = kernel_with(
        &profile(r#","allow":["tool"]"#),
        vec![tool("tool", true, true)],
    );
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, claim, vec![tool("tool", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    let events: Vec<Vec<u8>> = (1..=3)
        .map(|n| {
            json!({"type":"response.output_item.done","output_index":n-1,"item":{
                "type":"function_call","id":format!("fc_{n}"),"call_id":format!("call_{n}"),
                "name":"tool","arguments":"{}","status":"completed"}})
            .to_string()
            .into_bytes()
        })
        .collect();
    for event in events {
        k.drive_openai_event("alice", &id, claim, &event).unwrap();
    }
    let done = json!({"type":"response.completed","response":{"id":"resp_1","object":"response",
        "status":"completed","usage":{"input_tokens":1,"output_tokens":2,"total_tokens":3}}});
    k.drive_openai_event("alice", &id, claim, done.to_string().as_bytes())
        .unwrap();
    let intents = k.tool_calls_ready("alice", &id, claim).unwrap();
    assert_eq!(intents.value.len(), 3);
    let mut next = None;
    for intent in intents.value {
        next = k
            .tool_call_end("alice", &id, claim, &intent.call_id, Ok("1".into()))
            .unwrap()
            .value;
    }
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next else {
        panic!("expected continuation")
    };
    let input = body_of(&serde_json::from_str::<Value>(&next).unwrap())["input"].clone();
    let types: Vec<&str> = input
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        [
            "message",
            "function_call",
            "function_call",
            "function_call",
            "function_call_output",
            "function_call_output",
            "function_call_output"
        ]
    );
}

#[test]
fn ac9_a_non_empty_output_wins_over_the_streamed_items() {
    let mut k = kernel();
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, claim, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &item_done(&call_of("x", "notes_a", "{}")),
    )
    .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(&[call_of("c1", "notes_a", "{}")]),
    )
    .unwrap();
    let ran = k.tool_calls_ready("alice", &id, claim).unwrap();
    assert_eq!(ran.value.len(), 1);
    assert_eq!(ran.value[0].key, format!("{id}/c1"));
}

#[test]
fn ac10_a_job_item_that_leaves_ready_queues_the_request_and_the_call_s_end_sends_it() {
    let mut k = kernel();
    let (id, claim) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    let intents = k.tool_calls_ready("alice", &id, claim).unwrap();
    assert_eq!(intents.value.len(), 1);
    let tail = slots(&mut k).tail;
    let next = k
        .tool_call_end("alice", &id, claim, "c1", Ok("1".into()))
        .unwrap();
    // The same drive receives the committed continuation without a host stream or FIFO hop.
    let s = slots(&mut k);
    assert_eq!(s.tail, tail);
    assert_eq!(s.head, s.tail);
    assert!(matches!(
        next.value,
        Some(agent_kernel::openai::OpenAiNext::Request(_))
    ));
    assert!(starts(&k).is_empty());
    assert_eq!(lp(&mut k, &id)["state"], "driving");
}

#[test]
fn ac10_a_decided_ask_that_leaves_ready_sends_the_request_in_its_own_call() {
    let mut k = kernel_with(&profile(""), vec![tool("notes_a", true, true)]);
    let id = k.start("alice", "k", "o", "{}", IN).unwrap().value;
    attached(&mut k, "alice", &id);
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described("alice", &id, claim, vec![tool("notes_a", true, true)])
        .unwrap();
    k.drive_openai_head("alice", &id, claim, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event(
        "alice",
        &id,
        claim,
        &completed(&[call_of("c1", "notes_a", "{}")]),
    )
    .unwrap();
    let tail = slots(&mut k).tail;
    k.answer("alice", &id, "a1", "c1", r#"{"deny":true,"reason":"no"}"#)
        .unwrap();
    // The owner drive receives the continuation after the decision commits.
    assert_eq!(slots(&mut k).tail, tail);
    let next = k.drive_openai_end("alice", &id, claim, None).unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(next)) = next.value else {
        panic!("expected continuation")
    };
    assert_eq!(
        outputs(&serde_json::from_str::<Value>(&next).unwrap()),
        [("c1".to_string(), r#"{"error":"denied: no"}"#.to_string())]
    );
}

// ---- review r1

/// The `agent-tools` calls in the host log: each is made under the origin of the call that runs.
fn tools_effects(k: &K) -> Vec<HostCall> {
    k.host
        .calls
        .iter()
        .filter(|c| {
            matches!(
                c,
                HostCall::ToolsOpen { .. }
                    | HostCall::ToolsDescribe { .. }
                    | HostCall::ToolsCall { .. }
            )
        })
        .cloned()
        .collect()
}

// ---- review r2

/// F2.1 (9.5 "After a restart"; case 22 since S180): the restart step keeps an open job of an
/// idempotent tool, owed, and opens no toolset and sends no job again (and, by the r3 cut, no
/// request: the turn is `unknown`).
#[test]
fn review_restart_keeps_an_idempotent_job_and_opens_and_calls_nothing() {
    let mut k = kernel();
    let (id, claim) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    let ready = k.tool_calls_ready("alice", &id, claim).unwrap();
    assert_eq!(ready.value.len(), 1);
    assert_eq!(ready.value[0].key, format!("{id}/c1"));
    k.host.calls.clear();
    k.host.generation = 2;
    k.read("alice", &id, 0, None, 10).unwrap();
    assert_eq!(tools_effects(&k), [], "no ToolsOpen and no ToolsCall");
    assert_eq!(starts(&k), Vec::<Value>::new(), "no request");
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    assert_eq!(slots(&mut k).job, 0);
    assert_eq!(lp(&mut k, &id)["calls"][0]["st"], "reissue");
}

/// F2.2: the restart pass steps the sessions of every owner under the origin of the call that
/// armed it; it makes no `agent-tools` call for them. Their open and pending idempotent calls are
/// kept, owed (case 22), and each turn becomes `unknown` (the r3 cut: no request). Each owner's
/// next message runs her own again, in her call, before any request.
#[test]
fn review_the_restart_pass_makes_no_tools_effect_under_another_owner() {
    let mut k = kernel();
    let (a, a_claim) =
        session_with_driven_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &a, a_claim)
            .unwrap()
            .value
            .len(),
        1
    );
    // Ten calls: eight open jobs, two pending behind the session's job slots.
    let calls: Vec<Value> = (1..=10)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let (b, b_claim) = session_with_driven_calls(&mut k, "bob", "k", &calls);
    assert_eq!(
        k.tool_calls_ready("bob", &b, b_claim).unwrap().value.len(),
        8
    );
    assert!(
        calls_of(&k).is_empty(),
        "the owner drivers receive tool intents"
    );
    k.host.calls.clear();
    // A call of another owner sees the new boot and arms the pass.
    k.host.generation = 2;
    k.list("carol", None, 1).unwrap();
    let mut ended = false;
    for _ in 0..20 {
        let before = k.host.calls.len();
        k.timer("restart");
        if k.host.calls[before..].contains(&HostCall::TimerCancel {
            id: "restart".into(),
        }) {
            ended = true;
            break;
        }
    }
    assert!(ended, "the pass ends");
    assert_eq!(tools_effects(&k), [], "no agent-tools call in the pass");
    for id in [&a, &b] {
        assert_eq!(rec(&mut k, id).boot, 2);
        assert_eq!(lp(&mut k, id)["state"], "idle");
        assert_eq!(turn(&mut k, id), Turn::Unknown);
        assert_eq!(lp(&mut k, id)["jobs"].as_u64().unwrap_or(0), 0);
    }
    assert_eq!(starts(&k), Vec::<Value>::new(), "no request in the pass");
    // Each owner's next message runs her kept calls again, in her own call, under their keys.
    k.say("alice", &a, "s1", IN).unwrap();
    let alice = k.drive_begin("alice", &a).unwrap();
    assert!(alice.request.is_none());
    assert_eq!(
        k.toolset_begin("alice", &a, alice.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    let resumed = k
        .toolset_described(
            "alice",
            &a,
            alice.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let alice_keys: Vec<_> = k
        .tool_calls_ready("alice", &a, alice.turn)
        .unwrap()
        .value
        .into_iter()
        .map(|c| c.key)
        .collect();
    assert_eq!(alice_keys, [format!("{a}/c1")]);
    k.say("bob", &b, "s1", IN).unwrap();
    let bob_claim = k.drive_begin("bob", &b).unwrap();
    assert!(bob_claim.request.is_none());
    assert_eq!(
        k.toolset_begin("bob", &b, bob_claim.turn).unwrap(),
        Some(vec!["notes".into()])
    );
    let resumed = k
        .toolset_described(
            "bob",
            &b,
            bob_claim.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    assert_eq!(
        resumed.value,
        Some(agent_kernel::openai::OpenAiNext::AwaitTools)
    );
    let bob: Vec<_> = k
        .tool_calls_ready("bob", &b, bob_claim.turn)
        .unwrap()
        .value
        .into_iter()
        .map(|c| c.key)
        .collect();
    assert_eq!(
        bob,
        (1..=8).map(|n| format!("{b}/c{n}")).collect::<Vec<_>>()
    );
    assert!(
        tools_effects(&k).is_empty(),
        "host tools are opened only by owner drivers"
    );
    assert_eq!(
        starts(&k),
        Vec::<Value>::new(),
        "no request before the outputs"
    );
}

// ---- review r3 (the deputy's cut, 2026-11-25: J11 "shows the session as not running")

/// What a session's recovery may not do outside its owner's call: a model request (HTTPS), a
/// toolset open, describe or call (and the consent either can ask), or a provider start.
fn session_effects(k: &K, from: usize) -> Vec<HostCall> {
    k.host.calls[from..]
        .iter()
        .filter(|c| {
            matches!(
                c,
                HostCall::HttpsStart { .. }
                    | HostCall::ToolsOpen { .. }
                    | HostCall::ToolsDescribe { .. }
                    | HostCall::ToolsCall { .. }
                    | HostCall::StartProvider { .. }
                    | HostCall::Request(_)
            )
        })
        .cloned()
        .collect()
}

/// Runs the restart pass to its end, armed by a call of `by` (another owner).
fn restart_pass(k: &mut K, by: &str) {
    k.host.generation = 2;
    k.list(by, None, 1).unwrap();
    run_pass(k);
}

fn run_pass(k: &mut K) {
    for _ in 0..40 {
        let before = k.host.calls.len();
        k.timer("restart");
        if k.host.calls[before..].contains(&HostCall::TimerCancel {
            id: "restart".into(),
        }) {
            return;
        }
    }
    panic!("the pass does not end");
}

/// F3.2: recording the aborts past the quota stops the turn `stopped {quota}`; after a restart
/// that stop stays, and no request is sent.
#[test]
fn review_restart_abort_preserves_quota_stop_without_sending() {
    let mut k = kernel();
    let calls: Vec<Value> = (1..=10)
        .map(|n| call_of(&format!("c{n}"), "notes_b", "{}"))
        .collect();
    let id = session_with_calls(&mut k, "alice", "k", &calls);
    k.limits.owner_bytes = Usage::load(&mut k.state, "quota/alice").bytes;
    let from = k.host.calls.len();
    restart_pass(&mut k, "carol");
    let turn = turn(&mut k, &id);
    assert!(
        matches!(&turn, Turn::Idle { stop: Stop::Stopped { limit }, .. } if limit == "quota"),
        "{turn:?}"
    );
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    let https: Vec<_> = k.host.calls[from..]
        .iter()
        .filter(|c| matches!(c, HostCall::HttpsStart { .. }))
        .collect();
    assert!(https.is_empty(), "no HTTPS launch: {https:?}");
}

/// F3.1: a restarted mid-turn OpenAI session reads not running (`unknown`) with its open and
/// pending calls aborted, and the pass emits no session-scoped host effect for any session, in
/// any loop state, whoever armed it.
#[test]
fn review_a_restarted_mid_turn_session_reads_not_running_and_the_pass_sends_nothing() {
    let mut k = kernel();
    // Tools: eight open jobs and two pending.
    let calls: Vec<Value> = (1..=10)
        .map(|n| call_of(&format!("c{n}"), "notes_b", "{}"))
        .collect();
    let (tools, tools_claim) = session_with_driven_calls(&mut k, "alice", "k1", &calls);
    assert_eq!(
        k.tool_calls_ready("alice", &tools, tools_claim)
            .unwrap()
            .value
            .len(),
        8
    );
    // Requesting: a request in flight.
    let req = k.start("bob", "k2", "o", "{}", IN).unwrap().value;
    let req_claim = k.drive_begin("bob", &req).unwrap().turn;
    k.toolset_described(
        "bob",
        &req,
        req_claim,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    // Retrying: a 500.
    let retry = k.start("bob", "k3", "o", "{}", IN).unwrap().value;
    let retry_claim = k.drive_begin("bob", &retry).unwrap().turn;
    k.toolset_described(
        "bob",
        &retry,
        retry_claim,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_head("bob", &retry, retry_claim, 500, "application/json")
        .unwrap();
    k.drive_openai_end("bob", &retry, retry_claim, None)
        .unwrap();
    assert_eq!(lp(&mut k, &retry)["state"], "retrying");
    // Before the step, `list` already reports the turn the step will give (R6); bob's call
    // arms the pass that steps alice's session.
    k.host.generation = 2;
    let from = k.host.calls.len();
    let listed = k.list("bob", None, 10).unwrap();
    assert_eq!(listed.len(), 2);
    for info in &listed {
        assert!(info.turn.contains("unknown"), "{}", info.turn);
    }
    run_pass(&mut k);
    assert_eq!(
        session_effects(&k, from),
        [],
        "the pass sends and opens nothing"
    );
    for id in [&tools, &req, &retry] {
        assert_eq!(turn(&mut k, id), Turn::Unknown, "{id}");
        assert_eq!(lp(&mut k, id)["state"], "idle", "{id}");
        assert!(rec(&mut k, id).deadlines.is_empty(), "{id}");
    }
    assert_eq!(slots(&mut k).request, 0);
    assert_eq!(slots(&mut k).job, 0);
    // The ten calls read aborted, in the transcript.
    let all = read_all(&mut k, "alice", &tools);
    let aborted = all
        .iter()
        .filter(|e| e.to_string().contains("aborted"))
        .count();
    assert!(aborted >= 10, "{all:?}");
    assert_eq!(
        session_effects(&k, from),
        [],
        "reading sends nothing either"
    );
}

/// The same under the owner's own call (R6): a read steps the session and sends nothing.
#[test]
fn review_a_read_after_a_restart_steps_the_session_and_sends_nothing() {
    let mut k = kernel();
    let id = session_with_calls(&mut k, "alice", "k", &[call_of("c1", "notes_a", "{}")]);
    k.host.generation = 2;
    let from = k.host.calls.len();
    k.read("alice", &id, 0, None, 10).unwrap();
    assert_eq!(session_effects(&k, from), []);
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
}

/// J11 "she sends 'continue'": the owner's next message continues the session in her own call,
/// with the transcript up to the last finished message and the aborted outputs.
#[test]
fn review_the_owner_s_next_message_continues_under_her_own_call() {
    let mut k = kernel();
    let id = session_with_calls(&mut k, "alice", "k", &[call_of("c1", "notes_b", "{}")]);
    restart_pass(&mut k, "carol");
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"continue"}]"#)
        .unwrap();
    let claim = k.drive_begin("alice", &id).unwrap();
    assert!(claim.request.is_none(), "the owner first opens her toolset");
    let described = k
        .toolset_described(
            "alice",
            &id,
            claim.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected one request in alice's drive");
    };
    let after: Value = serde_json::from_str(&request).unwrap();
    assert!(starts(&k).is_empty(), "the owner driver sends the request");
    assert_eq!(outputs(&after), [("c1".to_string(), "aborted".to_string())]);
    assert!(body_of(&after).to_string().contains("continue"));
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
    assert_eq!(lp(&mut k, &id)["state"], "driving");
}

// ---- review r4 (the deputy's ruling, 2026-11-25)

/// F4.1: a turn waiting for a tool approval is mid-turn too. After a restart its ask closes
/// (`deny`, `by: kernel`, reason `restart`), its calls read `aborted`, the turn is `unknown`, the
/// pass sends and opens nothing, and the owner's next message starts a turn in her own call.
#[test]
fn review_a_restart_while_an_approval_is_open_stops_the_turn_and_the_next_message_starts_one() {
    let (mut k, id) = asking();
    assert!(matches!(turn(&mut k, &id), Turn::Waiting { .. }));
    k.host.generation = 2;
    let from = k.host.calls.len();
    k.list("carol", None, 1).unwrap();
    run_pass(&mut k);
    assert_eq!(
        session_effects(&k, from),
        [],
        "the pass sends and opens nothing"
    );
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    let r = rec(&mut k, &id);
    assert!(r.open.is_empty(), "the ask is closed");
    assert!(r.deadlines.is_empty(), "no ask deadline is left");
    let asks = entries(&mut k, "alice", &id, "ask");
    let decided = asks.last().unwrap();
    assert_eq!(decided["body"]["decision"]["outcome"], "deny");
    assert_eq!(decided["body"]["decision"]["by"], "kernel");
    assert_eq!(decided["body"]["decision"]["reason"], "restart");
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"continue"}]"#)
        .unwrap();
    let claim = k.drive_begin("alice", &id).unwrap();
    assert!(claim.request.is_none(), "the owner first opens her toolset");
    let described = k
        .toolset_described(
            "alice",
            &id,
            claim.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected one request in alice's drive");
    };
    let after: Value = serde_json::from_str(&request).unwrap();
    assert!(starts(&k).is_empty(), "the owner driver sends the request");
    let mut out = outputs(&after);
    out.sort();
    assert_eq!(
        out,
        [
            ("c1".to_string(), "aborted".to_string()),
            ("c2".to_string(), "aborted".to_string())
        ]
    );
    assert!(matches!(turn(&mut k, &id), Turn::Running { .. }));
    assert_eq!(lp(&mut k, &id)["state"], "driving");
}

/// F4.2: no model request of a session is dispatched under another origin. A continuation that
/// finds no request slot is refused `busy`, with nothing queued; when another owner's request
/// frees a slot in that owner's call, nothing is sent for it; the owner sends again.
#[test]
fn review_a_continuation_with_no_request_slot_is_refused_busy_and_never_sent_in_another_call() {
    let mut k = kernel();
    let (id, _) =
        session_with_driven_calls(&mut k, "alice", "k0", &[call_of("c1", "notes_b", "{}")]);
    restart_pass(&mut k, "carol");
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    // The kernel's eight request slots: alice 3, bob 4, carol 1.
    let bobs = fill_driven_requests(&mut k);
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"continue"}]"#)
        .unwrap();
    let r = k.drive_begin("alice", &id);
    assert!(matches!(r, Err(KernelError::Busy(_))), "{r:?}",);
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    let sl = slots(&mut k);
    assert_eq!(sl.head, sl.tail, "nothing waits in the FIFO");
    // Bob's request ends, in a call of bob's origin: nothing is sent for alice's session.
    complete_driven_bob(&mut k, &bobs[0]);
    assert!(starts(&k).is_empty(), "no request under bob's call");
    assert_eq!(turn(&mut k, &id), Turn::Unknown);
    // Alice's queued input is sent only in her own drive after the slot frees.
    let claim = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            claim.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected a request in alice's drive");
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(body_of(&request)["prompt_cache_key"], id);
    assert!(body_of(&request).to_string().contains("continue"));
    assert_eq!(lp(&mut k, &id)["state"], "driving");
}

// ---- review r5 (F5.1, the deputy's ruling, 2026-11-25)

fn fill_driven_requests(k: &mut K) -> Vec<(String, u64)> {
    let mut bobs = Vec::new();
    for (owner, n) in [("alice", 3), ("bob", 4), ("carol", 1)] {
        for i in 0..n {
            let id = k
                .start(owner, &format!("f-{owner}{i}"), "o", "{}", IN)
                .unwrap()
                .value;
            let claim = k.drive_begin(owner, &id).unwrap();
            let described = k
                .toolset_described(
                    owner,
                    &id,
                    claim.turn,
                    vec![tool("notes_a", true, true), tool("notes_b", true, false)],
                )
                .unwrap();
            let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
                panic!("expected a request for {owner}'s session");
            };
            let request: Value = serde_json::from_str(&request).unwrap();
            assert_eq!(body_of(&request)["prompt_cache_key"], id);
            if owner == "bob" {
                bobs.push((id, claim.turn));
            }
        }
    }
    assert_eq!(slots(k).request, 8);
    bobs
}

fn complete_driven_bob(k: &mut K, bob: &(String, u64)) {
    k.drive_openai_head("bob", &bob.0, bob.1, 200, "text/event-stream")
        .unwrap();
    k.drive_openai_event("bob", &bob.0, bob.1, &completed(&[]))
        .unwrap();
}

fn busy_stop() -> Stop {
    Stop::Stopped {
        limit: "busy".into(),
    }
}

/// F5.1: the request after a step's jobs, with no request slot free, does not wait where
/// another owner's call drains it: the turn stops `busy` with its state kept, nothing is sent in
/// bob's call, and alice's next message sends the step's output in her own call.
#[test]
fn review_r5_a_request_after_the_jobs_with_no_slot_stops_busy_and_never_goes_in_another_call() {
    let mut k = kernel();
    let (id, claim) =
        session_with_driven_calls(&mut k, "alice", "k0", &[call_of("c1", "notes_a", "{}")]);
    let jobs = k.tool_calls_ready("alice", &id, claim).unwrap().value;
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].key, format!("{id}/c1"));
    let bobs = fill_driven_requests(&mut k);
    let continuation = k
        .tool_call_end("alice", &id, claim, "c1", Ok("1".into()))
        .unwrap();
    assert_eq!(
        continuation.value,
        Some(agent_kernel::openai::OpenAiNext::Done)
    );
    complete_driven_bob(&mut k, &bobs[0]);
    assert!(
        matches!(turn(&mut k, &id), Turn::Idle { stop, .. } if stop == busy_stop()),
        "{:?}",
        turn(&mut k, &id)
    );
    assert_eq!(lp(&mut k, &id)["state"], "idle");
    let sl = slots(&mut k);
    assert_eq!(sl.head, sl.tail, "nothing waits in the FIFO");
    k.say("alice", &id, "s1", r#"[{"type":"text","text":"go on"}]"#)
        .unwrap();
    let next = k.drive_begin("alice", &id).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &id,
            next.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected a request in alice's next drive");
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(body_of(&request)["prompt_cache_key"], id);
    assert_eq!(outputs(&request), [("c1".to_string(), "1".to_string())]);
    assert!(starts(&k).is_empty());
}

/// F5.1: a job the FIFO started in bob's call runs under bob's origin, so the request after it
/// is not sent there either: the turn stops `busy`, and alice's next message continues it.
#[test]
fn review_r5_the_request_after_a_job_the_fifo_started_in_another_call_is_not_sent_there() {
    let mut k = kernel();
    let eight: Vec<Value> = (1..=8)
        .map(|n| call_of(&format!("c{n}"), "notes_a", "{}"))
        .collect();
    let (a1, a1_claim) = session_with_driven_calls(&mut k, "carol", "k1", &eight);
    assert_eq!(
        k.tool_calls_ready("carol", &a1, a1_claim)
            .unwrap()
            .value
            .len(),
        8
    );
    let (b, b_claim) = session_with_driven_calls(&mut k, "bob", "k1", &eight);
    let b_jobs = k.tool_calls_ready("bob", &b, b_claim).unwrap().value;
    assert_eq!(b_jobs.len(), 8);
    assert_eq!(slots(&mut k).job, 16);
    let (a2, a2_claim) =
        session_with_driven_calls(&mut k, "alice", "k2", &[call_of("x1", "notes_a", "{}")]);
    assert_eq!(
        k.tool_calls_ready("alice", &a2, a2_claim)
            .unwrap()
            .value
            .len(),
        0,
        "alice's drive waits for a job slot"
    );
    // Bob frees a job slot, but his call cannot start Alice's tool or model work.
    k.tool_call_end("bob", &b, b_claim, &b_jobs[0].call_id, Ok("1".into()))
        .unwrap();
    assert!(calls_of(&k).is_empty());
    assert!(starts(&k).is_empty());
    let alice_jobs = k.tool_calls_ready("alice", &a2, a2_claim).unwrap().value;
    assert_eq!(alice_jobs.len(), 1);
    assert_eq!(alice_jobs[0].key, format!("{a2}/x1"));
    let bobs = fill_driven_requests(&mut k);
    let continuation = k
        .tool_call_end("alice", &a2, a2_claim, "x1", Ok("2".into()))
        .unwrap();
    assert_eq!(
        continuation.value,
        Some(agent_kernel::openai::OpenAiNext::Done)
    );
    complete_driven_bob(&mut k, &bobs[0]);
    assert!(
        matches!(turn(&mut k, &a2), Turn::Idle { stop, .. } if stop == busy_stop()),
        "{:?}",
        turn(&mut k, &a2)
    );
    k.say("alice", &a2, "s1", r#"[{"type":"text","text":"go on"}]"#)
        .unwrap();
    let next = k.drive_begin("alice", &a2).unwrap();
    let described = k
        .toolset_described(
            "alice",
            &a2,
            next.turn,
            vec![tool("notes_a", true, true), tool("notes_b", true, false)],
        )
        .unwrap();
    let Some(agent_kernel::openai::OpenAiNext::Request(request)) = described.value else {
        panic!("expected a request in alice's next drive");
    };
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(body_of(&request)["prompt_cache_key"], a2);
    assert_eq!(outputs(&request), [("x1".to_string(), "2".to_string())]);
    assert!(starts(&k).is_empty());
}

/// F5.1: a retry that finds no request slot does not wait in the FIFO: the turn stops `busy`
/// and nothing is sent for it in bob's call.
#[test]
fn review_r5_a_retry_with_no_slot_stops_busy_and_never_goes_in_another_call() {
    let mut k = kernel();
    let id = k.start("alice", "k0", "o", "{}", IN).unwrap().value;
    let claim = k.drive_begin("alice", &id).unwrap().turn;
    k.toolset_described(
        "alice",
        &id,
        claim,
        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
    )
    .unwrap();
    k.drive_openai_end("alice", &id, claim, Some("idle-timeout"))
        .unwrap();
    assert_eq!(lp(&mut k, &id)["state"], "retrying");
    let bobs = fill_driven_requests(&mut k);
    k.host.now += 60_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    let resumed = k.drive_openai_end("alice", &id, claim, None).unwrap();
    assert_eq!(resumed.value, Some(agent_kernel::openai::OpenAiNext::Done));
    complete_driven_bob(&mut k, &bobs[0]);
    assert!(
        matches!(turn(&mut k, &id), Turn::Idle { stop, .. } if stop == busy_stop()),
        "{:?}",
        turn(&mut k, &id)
    );
    let sl = slots(&mut k);
    assert_eq!(sl.head, sl.tail, "nothing waits in the FIFO");
}

/// Stage D's state I/O budget (17): four parallel jobs per Responses step. Compare
/// equally compacted active inputs at two different total history lengths.
#[test]
#[ignore = "slow: feeds 1,000 four-job Responses steps through the kernel"]
fn s128_stage_d_state_bytes_per_step() {
    fn measure(history: u64) -> (u64, u64) {
        let mut k = kernel();
        let id = k.start("alice", "load", "o", "{}", IN).unwrap().value;
        attached(&mut k, "alice", &id);
        let mut turn = k.drive_begin("alice", &id).unwrap().turn;
        let described = k
            .toolset_described(
                "alice",
                &id,
                turn,
                vec![tool("notes_a", true, true), tool("notes_b", true, false)],
            )
            .unwrap();
        assert!(matches!(
            described.value,
            Some(agent_kernel::openai::OpenAiNext::Request(_))
        ));
        let step = |k: &mut K, turn: &mut u64, n, compact: bool| {
            // End every ten model steps so the 1,000-step history does not hit the
            // per-turn cap. Both samples start at the same point in this cycle.
            if n > 1 && (n - 1) % 10 == 0 {
                k.drive_openai_head("alice", &id, *turn, 200, "text/event-stream")
                    .unwrap();
                let ended = k
                    .drive_openai_event("alice", &id, *turn, &completed(&[]))
                    .unwrap();
                assert_eq!(ended.value, Some(agent_kernel::openai::OpenAiNext::Done));
                k.say("alice", &id, &format!("load-{n}"), IN).unwrap();
                *turn = k.drive_begin("alice", &id).unwrap().turn;
                let described = k
                    .toolset_described(
                        "alice",
                        &id,
                        *turn,
                        vec![tool("notes_a", true, true), tool("notes_b", true, false)],
                    )
                    .unwrap();
                assert!(matches!(
                    described.value,
                    Some(agent_kernel::openai::OpenAiNext::Request(_))
                ));
            }
            let mut output: Vec<_> = (0..4)
                .map(|j| call_of(&format!("{n}-{j}"), "notes_a", "{}"))
                .collect();
            if compact {
                output.insert(
                    0,
                    json!({"type":"compaction","encrypted_content":"summary"}),
                );
            }
            k.drive_openai_head("alice", &id, *turn, 200, "text/event-stream")
                .unwrap();
            k.drive_openai_event("alice", &id, *turn, &completed(&output))
                .unwrap();
            let running = k.tool_calls_ready("alice", &id, *turn).unwrap().value;
            assert_eq!(running.len(), 4, "four jobs running at step {n}");
            for (i, call) in running.into_iter().enumerate() {
                let next = k
                    .tool_call_end(
                        "alice",
                        &id,
                        *turn,
                        &call.call_id,
                        Ok(json!("fixture result").to_string()),
                    )
                    .unwrap();
                if i == 3 {
                    assert!(matches!(
                        next.value,
                        Some(agent_kernel::openai::OpenAiNext::Request(_))
                    ));
                }
            }
            k.host.calls.clear();
        };
        for n in 1..=history {
            step(&mut k, &mut turn, n, n % 10 == 0);
        }
        k.state.reset_counts();
        const SAMPLE: u64 = 128;
        for n in history + 1..=history + SAMPLE {
            step(&mut k, &mut turn, n, n % 10 == 0);
        }
        let counts = k.state.counts();
        (counts.bytes_read / SAMPLE, counts.bytes_written / SAMPLE)
    }

    let (early_read, early_write) = measure(10);
    let (late_read, late_write) = measure(1_000);
    let early = early_read + early_write;
    let late = late_read + late_write;
    println!(
        "stage D bytes per step at 10: {early_read} read + {early_write} written;          at 1000: {late_read} read + {late_write} written"
    );
    assert!(early <= 4 << 20 && late <= 4 << 20);
    assert!(
        late_read.abs_diff(early_read) * 10 <= early_read,
        "state reads changed from {early_read} to {late_read}"
    );
    assert!(
        late.abs_diff(early) * 10 <= early,
        "combined state I/O grew from {early} to {late}"
    );
}
