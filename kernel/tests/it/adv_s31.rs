//! Adversary, S31: attacks on session allows (TECHNICAL 9.6, 14).

use agent_kernel::active::Slots;
use agent_kernel::adapters::claude::ClaudeAdapter;
use agent_kernel::*;
use serde_json::{json, Value};

type K = Kernel<MemState, FakeHost>;

const IN: &str = r#"[{"type":"text","text":"hi"}]"#;
const SESSION: &str = r#"{"allow":true,"for":"session"}"#;

fn kernel() -> K {
    let mut st = MemState::new();
    st.put(
        "profile/p",
        br#"{"mode":"manual","tools":["Read"],"max-turns":20}"#.to_vec(),
    )
    .unwrap();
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
    Kernel::new(st, host)
}

fn started(k: &mut K, who: &str) -> String {
    let id = k.start(who, "k", "p", "{}", IN).unwrap().value;
    k.attach(who, &id, 0).unwrap();
    k.drive_begin(who, &id).unwrap();
    id
}

fn feed(k: &mut K, a: &mut ClaudeAdapter, id: &str, line: Value) -> Vec<AnswerIntent> {
    let turn = Record::load(&mut k.state, id).unwrap().drive_turn;
    let mut answers = Vec::new();
    for out in a.line(line.to_string().as_bytes(), 1000) {
        answers.extend(
            k.drive_claude_event("alice", id, turn, ProviderEvent::Out(out))
                .unwrap()
                .value,
        );
    }
    answers
}

fn ask(
    k: &mut K,
    a: &mut ClaudeAdapter,
    s: &str,
    id: &str,
    kind: &str,
    tool: &str,
    input: Value,
) -> Vec<AnswerIntent> {
    let line = json!({"type": kind, "id": id, "tool": tool, "input": input,
        "tool_use_id": format!("t-{id}"), "expires-at": 9000});
    feed(k, a, s, line)
}

fn kernel_allowed(answers: &[AnswerIntent], id: &str) -> bool {
    answers
        .iter()
        .any(|a| a.ask == id && matches!(a.decision, AnswerDecision::Allow(_)))
}

/// The owner allows `ls` (sandboxed) for the session; then the agent asks to run the same command
/// with `dangerouslyDisableSandbox: true`. The owner never saw or allowed an unsandboxed run, yet
/// the kernel answers it `allow` from the session allow: the allow widens from "this command in the
/// sandbox" to "this command outside the sandbox" (the reach looks at `command` only).
#[test]
fn adv_s31_bash_allow_covers_sandbox_escape() {
    let mut k = kernel();
    let s = started(&mut k, "alice");
    let mut a = ClaudeAdapter::new();
    ask(
        &mut k,
        &mut a,
        &s,
        "a1",
        "ask",
        "Bash",
        json!({"command": "ls"}),
    );
    assert_eq!(
        k.answer_begin("alice", &s, "k1", "a1", SESSION)
            .unwrap()
            .value
            .unwrap()
            .decision,
        AnswerDecision::Allow(None)
    );
    feed(
        &mut k,
        &mut a,
        &s,
        json!({"type":"ask-resolved","id":"a1","by":"answered","outcome":"allow"}),
    );
    let answers = ask(
        &mut k,
        &mut a,
        &s,
        "a2",
        "ask",
        "Bash",
        json!({"command": "ls", "dangerouslyDisableSandbox": true}),
    );
    assert!(
        !kernel_allowed(&answers, "a2"),
        "an unsandboxed run was allowed from a sandboxed session allow"
    );
}
