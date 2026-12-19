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

fn reply(k: &mut K, id: &str, output: &[Value]) -> Option<Value> {
    let turn = rec(k, id).drive_turn;
    k.drive_openai_head("alice", id, turn, 200, "text/event-stream")
        .unwrap();
    let result = k
        .drive_openai_event("alice", id, turn, &done(output, Some((10, 5))))
        .unwrap();
    match result.value {
        Some(agent_kernel::openai::OpenAiNext::Request(request)) => {
            let envelope: Value = serde_json::from_str(&request).unwrap();
            Some(serde_json::from_str(envelope["body"].as_str().unwrap()).unwrap())
        }
        _ => None,
    }
}

fn start_root(k: &mut K) -> String {
    crate::fixture_access::put(&mut k.state, "access/alice", br#"["root"]"#.to_vec()).unwrap();
    let id = k.start("alice", "k", "root", "{}", IN).unwrap().value;
    k.drive_begin("alice", &id).unwrap();
    id
}

fn children(k: &mut K, root: &str) -> Vec<String> {
    rec(k, root).children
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
    let turn = rec(k, &root).drive_turn;
    assert!(k
        .tool_calls_ready("alice", &root, turn)
        .unwrap()
        .value
        .is_empty());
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
fn s591_ac1_only_page_receives_manager_reallow_hint() {
    let mut k = kernel("");
    crate::fixture_access::put(&mut k.state, "access/page", br#"["root"]"#.to_vec()).unwrap();
    edit_root(&mut k);
    let page = k.check_named("page", "root", "{}");
    let client = k.check_named("alice", "root", "{}");
    assert_eq!(
        page[0].reason,
        format!("{CHANGED}; allow it again in the manager")
    );
    assert_eq!(client[0].reason, CHANGED);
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

/// AC4. A direct drive checks the edited root before dispatching its pending task. The refusal
/// stays typed with the pinned reason and no child or model request escapes.
#[test]
fn ac4_task_step_one_on_an_edited_root_is_refused_changed_and_starts_no_child() {
    let mut k = kernel("");
    let root = start_root(&mut k);
    edit_root(&mut k);
    assert!(reply(&mut k, &root, &[task("c1", "foreman", "x")]).is_none());
    let turn = rec(&mut k, &root).drive_turn;
    let refusal = refusal_of(k.tool_calls_ready("alice", &root, turn));
    assert_eq!(refusal, profile_refusal(CHANGED));
    assert!(children(&mut k, &root).is_empty());
    assert!(k
        .host
        .calls
        .iter()
        .all(|c| !matches!(c, HostCall::HttpsStart { .. })));
}

/// AC5. A retry of a loop saved before stage F (no `limits-compiled`, no caps) whose profile was
/// edited emits no request intent and ends the turn refused. Hand mutant: delete the
/// `limits_compiled` guard at the top of `go` (openai/run.rs); the retry then emits a request.
#[test]
fn ac5_a_timer_retry_of_a_legacy_loop_on_an_edited_profile_sends_nothing() {
    let mut k = kernel(r#","max-tokens":100"#);
    let id = start_root(&mut k);
    let turn = rec(&mut k, &id).drive_turn;
    k.drive_openai_head("alice", &id, turn, 503, "application/json")
        .unwrap();
    k.drive_openai_end("alice", &id, turn, None).unwrap();
    assert_eq!(lp(&mut k, &id)["state"], "retrying");
    let key = format!("loop/{id}");
    let mut v = lp(&mut k, &id);
    v.as_object_mut().unwrap().remove("limits-compiled");
    v["policy"].as_object_mut().unwrap().remove("max-tokens");
    k.state.put(&key, serde_json::to_vec(&v).unwrap()).unwrap();
    // A pre-drive saved loop has no live owner claim. The retry timer owns this step.
    let mut old = rec(&mut k, &id);
    old.drive_active = false;
    old.save(&mut k.state).unwrap();
    edit_root(&mut k);
    let sent = k
        .host
        .calls
        .iter()
        .filter(|c| matches!(c, HostCall::HttpsStart { .. }))
        .count();
    k.host.now += 1_000_000;
    k.host.firing_origin = Some("alice".into());
    k.timer(&format!("s/{id}"));
    assert_eq!(
        k.host
            .calls
            .iter()
            .filter(|c| matches!(c, HostCall::HttpsStart { .. }))
            .count(),
        sent,
        "the retry sends nothing"
    );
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
