//! S179-4: the refusal reasons of S168 r1 F1.1 and F1.2 (design/TECHNICAL.md 9.7 "Revoking", 9.10
//! "Pinned entries", cases 80 and 83), each pinned end to end so a path that falls back to another
//! reason turns red.
//!
//! AC1 (`start` on a profile edited since the participant allowed it) is pinned by
//! `ac1_start_on_an_edited_root_says_changed` below, field and reason (S180-2, #174);
//! `regress_s168::stale_profile_disappears_and_requires_readoption_and_reallow` asserts the
//! reason alone.

use agent_kernel::active::Slots;
use agent_kernel::*;
use serde_json::{json, Value};

type K = Kernel<MemState, FakeHost>;

const IN: &str = r#"[{"type":"text","text":"hi"}]"#;
const MORE: &str = r#"[{"type":"text","text":"more"}]"#;
const CHANGED: &str = "changed since the participant allowed it";

fn tool(name: &str, parallel: bool) -> Tool {
    Tool {
        name: name.into(),
        description: format!("does {name}"),
        input_schema: r#"{"type":"object","properties":{}}"#.into(),
        parallel,
        idempotent: false,
    }
}

fn openai(extra: &str) -> String {
    format!(r#"{{"backend":"openai","model":"gpt-5","system-prompt":{{"replace":"x"}}{extra}}}"#)
}

/// Alice's root profile `root` (delegates `foreman` and `validator`, `task` allowed) with `extra`
/// fields; the children are plain OpenAI profiles of the same model; bob has the plain `o`.
fn kernel(root_extra: &str) -> K {
    let mut st = MemState::new();
    let root = openai(&format!(
        r#","delegates":["foreman","validator"],"allow":["task"]{root_extra}"#
    ));
    st.put("profile/root", root.into_bytes()).unwrap();
    st.put("profile/foreman", openai("").into_bytes()).unwrap();
    st.put("profile/validator", openai("").into_bytes())
        .unwrap();
    st.put(
        "profile/o",
        openai(r#","toolsets":["notes"],"allow":["notes_*"]"#).into_bytes(),
    )
    .unwrap();
    crate::fixture_access::put(&mut st, "access/alice", br#"["root"]"#.to_vec()).unwrap();
    crate::fixture_access::put(&mut st, "access/bob", br#"["o"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    let host = FakeHost {
        generation: 1,
        now: 1_000_000,
        tools: vec![tool("notes_a", true), tool("notes_b", false)],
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

fn stream_of(k: &mut K, id: &str) -> String {
    lp(k, id)["stream"].as_str().unwrap().to_string()
}

fn bodies(k: &K) -> Vec<Value> {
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

fn sse_head() -> Vec<u8> {
    json!({"status": 200, "headers": {"content-type": "text/event-stream"}})
        .to_string()
        .into_bytes()
}

fn done(output: &[Value], usage: Option<(u64, u64)>) -> Vec<u8> {
    let mut r = json!({"id":"r","output":output});
    if let Some((i, o)) = usage {
        r["usage"] = json!({"input_tokens": i, "output_tokens": o});
    }
    json!({"type":"response.completed","response":r})
        .to_string()
        .into_bytes()
}

fn task(id: &str, profile: &str, input: &str) -> Value {
    json!({"type":"function_call","id":"fc","call_id":id,"name":"task",
        "arguments": json!({"profile": profile, "input": input}).to_string()})
}

fn last_seq(k: &mut K, s: &str) -> u64 {
    k.state
        .get(&format!("stream/{s}"))
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["last"].as_u64())
        .unwrap_or(0)
}

/// Delivers the head and a completed response on the session's current request, without ending
/// the stream.
fn deliver(k: &mut K, id: &str, output: &[Value], usage: Option<(u64, u64)>) -> String {
    let s = stream_of(k, id);
    let n = last_seq(k, &s);
    k.provider_lines(&s, vec![(n + 1, sse_head()), (n + 2, done(output, usage))])
        .unwrap();
    s
}

fn reply(k: &mut K, id: &str, output: &[Value]) {
    let s = deliver(k, id, output, Some((10, 5)));
    k.provider_ended_with(&s, None).unwrap();
}

fn start_root(k: &mut K) -> String {
    crate::fixture_access::put(&mut k.state, "access/alice", br#"["root"]"#.to_vec()).unwrap();
    k.start("alice", "k", "root", "{}", IN).unwrap().value
}

fn children(k: &mut K, root: &str) -> Vec<String> {
    rec(k, root).children
}

fn output_of(req: &Value, call: &str) -> Value {
    let o = outputs(req)
        .into_iter()
        .find(|(c, _)| c == call)
        .unwrap_or_else(|| panic!("no output for {call}: {:?}", outputs(req)))
        .1;
    serde_json::from_str(&o).unwrap_or(Value::String(o))
}

/// `(call id, output)` of the function outputs a request carries.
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

/// A root that asks two children for work: the root's id and the two child ids.
fn root_with_two(k: &mut K) -> (String, String, String) {
    let root = start_root(k);
    reply(
        k,
        &root,
        &[
            task("c1", "foreman", "do A"),
            task("c2", "validator", "do B"),
        ],
    );
    let kids = children(k, &root);
    assert_eq!(kids.len(), 2, "{kids:?}");
    (root, kids[0].clone(), kids[1].clone())
}

/// Edits the root profile after the participant allowed it (the access entry pins the old bytes).
fn edit_root(k: &mut K) {
    let edited = openai(r#","delegates":["foreman","validator"],"allow":["task"],"max-tokens":7"#);
    let mut rows: Vec<Value> = serde_json::from_slice(&k.state.get("profiles").unwrap()).unwrap();
    let row = rows.iter_mut().find(|r| r["name"] == "root").unwrap();
    row["digest"] = json!(agent_kernel::access::digest(edited.as_bytes()));
    row["rev"] = json!(row["rev"].as_u64().unwrap() + 1);
    k.state
        .put("profiles", serde_json::to_vec(&rows).unwrap())
        .unwrap();
    k.state.put("profile/root", edited.into_bytes()).unwrap();
}

fn refusal_of<T: std::fmt::Debug>(r: Result<T, KernelError>) -> (String, String) {
    match r {
        Err(KernelError::Refused(rs)) => (rs[0].field.clone(), rs[0].reason.clone()),
        other => panic!("{other:?}"),
    }
}

fn profile_refusal(reason: &str) -> (String, String) {
    ("profile".into(), reason.into())
}

/// AC2. Hand mutant: in `profile_access_error` (sessions.rs) drop the `row.stale` branch, or
/// change its text.
#[test]
fn ac2_start_on_a_stale_profile_says_its_offer_changed() {
    let mut k = kernel("");
    let mut rows: Vec<Value> = serde_json::from_slice(&k.state.get("profiles").unwrap()).unwrap();
    let row = rows.iter_mut().find(|r| r["name"] == "root").unwrap();
    row["stale"] = json!(true);
    k.state
        .put("profiles", serde_json::to_vec(&rows).unwrap())
        .unwrap();
    assert_eq!(
        refusal_of(k.start("alice", "k", "root", "{}", IN)),
        profile_refusal("its offer changed")
    );
}

/// AC3. Hand mutants: in `say`, `answer` (allow) or `interrupt` (replacement) of sessions.rs,
/// return `Self::revoked()` instead of `work_access_error`; each test below turns red alone.
fn child_of_edited_root() -> (K, String) {
    let mut k = kernel("");
    let (_root, kid, _other) = root_with_two(&mut k);
    edit_root(&mut k);
    (k, kid)
}

#[test]
fn ac1_start_on_an_edited_root_says_changed() {
    let mut k = kernel("");
    edit_root(&mut k);
    assert_eq!(
        refusal_of(k.start("alice", "k", "root", "{}", IN)),
        profile_refusal(CHANGED)
    );
}

#[test]
fn ac3_say_on_a_child_of_an_edited_root_says_changed() {
    let (mut k, kid) = child_of_edited_root();
    assert_eq!(
        refusal_of(k.say("alice", &kid, "s", MORE)),
        profile_refusal(CHANGED)
    );
}

#[test]
fn ac3_a_session_allow_on_a_child_of_an_edited_root_says_changed() {
    let (mut k, kid) = child_of_edited_root();
    assert_eq!(
        refusal_of(k.answer(
            "alice",
            &kid,
            "a",
            "ask",
            r#"{"allow":true,"for":"session"}"#
        )),
        profile_refusal(CHANGED)
    );
}

#[test]
fn ac3_a_replacement_on_a_child_of_an_edited_root_says_changed() {
    let (mut k, kid) = child_of_edited_root();
    assert_eq!(
        refusal_of(k.interrupt("alice", &kid, Some(MORE))),
        profile_refusal(CHANGED)
    );
}

/// AC4. Hand mutant: in `task.rs` step 1, build the reason from `Self::revoked()` (or the fixed
/// fallback text) instead of `work_access_error`.
#[test]
fn ac4_task_step_one_on_an_edited_root_is_refused_changed_and_starts_no_child() {
    let mut k = kernel("");
    let root = start_root(&mut k);
    edit_root(&mut k);
    reply(&mut k, &root, &[task("c1", "foreman", "x")]);
    let b = bodies(&k).last().unwrap().clone();
    let out = output_of(&b, "c1");
    assert_eq!(out["err"]["code"], "refused", "{out}");
    assert_eq!(out["err"]["refusals"][0]["field"], "profile");
    assert_eq!(out["err"]["refusals"][0]["reason"], CHANGED);
    assert!(children(&mut k, &root).is_empty());
}

/// AC5. A retry of a loop saved before stage F (no `limits-compiled`, no caps) whose profile was
/// edited sends nothing and ends the turn refused. Hand mutant: delete the `limits_compiled`
/// guard at the top of `go` (openai/run.rs); the retry then sends a request.
#[test]
fn ac5_a_timer_retry_of_a_legacy_loop_on_an_edited_profile_sends_nothing() {
    let mut k = kernel(r#","max-tokens":100"#);
    let id = start_root(&mut k);
    let s = stream_of(&mut k, &id);
    k.provider_lines(
        &s,
        vec![(
            1,
            json!({"status": 503, "headers": {"content-type": "application/json"}})
                .to_string()
                .into_bytes(),
        )],
    )
    .unwrap();
    k.provider_ended_with(&s, None).unwrap();
    assert_eq!(lp(&mut k, &id)["state"], "retrying");
    let key = format!("loop/{id}");
    let mut v = lp(&mut k, &id);
    v.as_object_mut().unwrap().remove("limits-compiled");
    v["policy"].as_object_mut().unwrap().remove("max-tokens");
    k.state.put(&key, serde_json::to_vec(&v).unwrap()).unwrap();
    edit_root(&mut k);
    let sent = bodies(&k).len();
    k.host.now += 1_000_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    assert_eq!(bodies(&k).len(), sent, "the retry sends nothing");
    match rec(&mut k, &id).turn {
        Turn::Idle { stop, .. } => assert_eq!(
            stop,
            Stop::Failed {
                error: "refused".into(),
                cause: Some(CHANGED.into())
            }
        ),
        t => panic!("{t:?}"),
    }
}
