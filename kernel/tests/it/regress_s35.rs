//! S35 user-sim (Alice on watane's host, slice/s99 9ba0c13 with the foreman's fake `claude`):
//! failures seen on the real programs, pinned at the kernel crate.

use agent_kernel::active::Slots;
use agent_kernel::*;
use serde_json::Value;
use std::{cell::RefCell, collections::BTreeMap};

type K = Kernel<MemState, FakeHost>;

const P: &str =
    r#"{"backend":"claude","model":"sonnet","tools":["Read"],"allow":["Read(**)"],"partial":true}"#;
const IN: &str = r#"[{"type":"text","text":"hello"}]"#;
const WS: &str = "scratch:0123456789abcdef0123456789abcdef";
const UUID: &str = "5b1f0a52-3c1e-4c53-9d0e-7a1d3f6c2b11";
thread_local! { static ADAPTERS: RefCell<BTreeMap<String, Vec<u8>>> = const { RefCell::new(BTreeMap::new()) }; }

fn begin(k: &mut K, id: &str) -> DriveIntent {
    k.drive_begin("alice", id).unwrap()
}

fn feed(k: &mut K, id: &str, lines: Vec<(u64, Vec<u8>)>) -> Vec<Push> {
    use agent_kernel::adapters::claude::{facts, ClaudeAdapter, Fact};
    let turn = Record::load(&mut k.state, id).unwrap().drive_turn;
    let saved = ADAPTERS.with(|a| a.borrow().get(id).cloned());
    let mut adapter = ClaudeAdapter::from_state(saved.as_deref(), true);
    let mut pushes = Vec::new();
    for (_, raw) in lines {
        for fact in facts(&raw) {
            let event = match fact {
                Fact::Workspace(v) => ProviderEvent::Workspace(v),
                Fact::ConsentPending(v) => ProviderEvent::Consent(Some(v)),
                Fact::Session(v) => ProviderEvent::ClaudeSession(v),
                Fact::Folder(v) => ProviderEvent::Folder(v),
            };
            pushes.extend(
                k.drive_claude_event("alice", id, turn, event)
                    .unwrap()
                    .pushes,
            );
        }
        if serde_json::from_slice::<Value>(&raw)
            .ok()
            .is_some_and(|v| v["type"] == "initialized")
        {
            pushes.extend(
                k.drive_claude_event("alice", id, turn, ProviderEvent::Consent(None))
                    .unwrap()
                    .pushes,
            );
        }
        for out in adapter.line(&raw, k.host.now) {
            pushes.extend(
                k.drive_claude_event("alice", id, turn, ProviderEvent::Out(out))
                    .unwrap()
                    .pushes,
            );
        }
    }
    ADAPTERS.with(|a| {
        a.borrow_mut().insert(id.into(), adapter.to_state());
    });
    pushes
}

fn kernel() -> K {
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
        ..FakeHost::default()
    };
    Kernel::new(st, host)
}

fn fake_lines() -> Vec<Vec<u8>> {
    include_str!("../fixtures/adapters/fake_default.jsonl")
        .lines()
        .map(|l| l.as_bytes().to_vec())
        .collect()
}

/// Alice's session after its first direct drive ended idle, her owner stream attached:
/// (session, drive identity, owner stream).
fn idle_session(k: &mut K) -> (String, String, String) {
    let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
    begin(k, &id);
    let t = id.clone();
    let Attached::Live { stream: o } = k.attach("alice", &id, 0).unwrap().value else {
        panic!("not live");
    };
    let init = format!(r#"{{"type":"initialized","workspace":"{WS}"}}"#);
    let sys = format!(r#"{{"type":"system","subtype":"init","session_id":"{UUID}"}}"#);
    let mut batch = vec![(1, init.into_bytes()), (2, sys.into_bytes())];
    batch.extend((3..).zip(fake_lines().into_iter().skip(1)));
    feed(k, &t, batch);
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Idle { .. }
    ));
    (id, t, o)
}

/// The entry indexes the owner stream got: an `entry` item's `i`, or an update's `_meta.watane.i`.
fn live_indexes(k: &K, owner: &str, from: usize) -> Vec<u64> {
    k.host.calls[from..]
        .iter()
        .filter_map(|c| match c {
            HostCall::Push { stream, value } if stream == owner => {
                let w = &value["_meta"]["watane"];
                if w["type"] == "entry" {
                    w["entry"]["i"].as_u64()
                } else {
                    w["i"].as_u64()
                }
            }
            _ => None,
        })
        .collect()
}

fn entries(k: &mut K, id: &str) -> Vec<Value> {
    k.read("alice", id, 0, None, 256)
        .unwrap()
        .entries
        .iter()
        .map(|e| serde_json::from_str(e).unwrap())
        .collect()
}

/// On the host, Alice's second message in a session ("turn two") never showed while the turn ran:
/// the owner stream got the `turn` entry (i 7) and the agent's reply, but nothing with i 6, her
/// own message; it appeared only after a reload. Every stored entry goes out live once with its
/// index (9.4, S35-fix1), and the user's message has no other way to the page.
#[test]
fn regress_s35_say_user_message_goes_out_live() {
    let mut k = kernel();
    let (id, _, o) = idle_session(&mut k);
    let from = k.host.calls.len();
    let n = k.say("alice", &id, "s2", "turn two").unwrap().value;
    let msg = entries(&mut k, &id)
        .into_iter()
        .find(|e| e["kind"] == "message" && e["body"]["content"][0]["text"] == "turn two")
        .expect("her message is stored");
    let i = msg["i"].as_u64().unwrap();
    let live = live_indexes(&k, &o, from);
    assert!(
        live.contains(&i),
        "say returned {n}; her message is entry {i}, the owner stream got only {live:?}"
    );
}

/// On the host, `say("/x")` on an idle Claude session returned ok, stored the message and a
/// `running` turn, and the session stayed Working for good: `claude-session.say` refuses
/// `slash-command` (4.5) and the component drops that error (2.1), so no turn end ever comes; a
/// later `say` only queued. Case 11 of 16: `say("/x")` is refused.
#[test]
fn regress_s35_say_slash_command_is_refused() {
    let mut k = kernel();
    let (id, _, _) = idle_session(&mut k);
    let before = entries(&mut k, &id).len();
    let r = k.say("alice", &id, "s2", "/x");
    assert!(
        r.is_err(),
        "say(\"/x\") was accepted: {:?}",
        r.map(|c| c.value)
    );
    assert_eq!(
        entries(&mut k, &id).len(),
        before,
        "a refused say stores nothing"
    );
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Idle { .. }
    ));
}

fn dump(k: &K) -> Vec<(String, Vec<u8>)> {
    k.state
        .entries()
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect()
}

fn say_text(k: &mut K, id: &str, key: &str, input: &str) -> Result<(), KernelError> {
    k.say("alice", id, key, input).map(|_| ())
}

fn slash_refusal(r: Result<(), KernelError>) {
    match r {
        Err(KernelError::Refused(v)) => {
            assert_eq!(v.len(), 1);
            assert_eq!(
                (v[0].field.as_str(), v[0].reason.as_str()),
                ("input", "slash-command")
            );
        }
        other => panic!("not refused slash-command: {other:?}"),
    }
}

/// AC3: the slash rule at `start`, `say` and an `interrupt` replacement, white space as host 19.3.
#[test]
fn ac3_slash_rule_at_start_say_and_interrupt() {
    let refused_inputs = [
        "/x",
        " /x",
        "\u{feff}/x",
        "\u{200b}/x",
        "\t/x",
        "\u{a0}/x",
        "\u{2028}/x",
        r#"[{"type":"text","text":" /x"}]"#,
        r#"[{"type":"image","data":"AA==","mimeType":"image/png"},{"type":"text","text":"/x"}]"#,
    ];
    for (n, input) in refused_inputs.iter().enumerate() {
        let mut k = kernel();
        let before_start = dump(&k);
        slash_refusal(k.start("alice", "k9", "p", "{}", input).map(|_| ()));
        assert!(dump(&k) == before_start, "start wrote for {input:?}");
        let (id, _, _) = idle_session(&mut k);
        let before = dump(&k);
        slash_refusal(say_text(&mut k, &id, &format!("s{n}"), input));
        assert!(dump(&k) == before, "say wrote for {input:?}");
        slash_refusal(k.interrupt("alice", &id, Some(input)).map(|_| ()));
        assert!(dump(&k) == before, "interrupt wrote for {input:?}");
    }
    for input in ["a /x", "x/"] {
        let mut k = kernel();
        let (id, _, _) = idle_session(&mut k);
        say_text(&mut k, &id, "s1", input).unwrap();
        let mut k = kernel();
        k.start("alice", "k9", "p", "{}", input).unwrap();
    }
}

/// AC2: the live `i` set equals `read`'s across successive turns, including a queued input.
#[test]
fn ac2_live_indexes_equal_reads_over_two_turns() {
    let mut k = kernel();
    let from = k.host.calls.len();
    let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
    begin(&mut k, &id);
    let t = id.clone();
    let Attached::Live { stream: o } = k.attach("alice", &id, 0).unwrap().value else {
        panic!("not live");
    };
    let init = format!(r#"{{"type":"initialized","workspace":"{WS}"}}"#);
    let sys = format!(r#"{{"type":"system","subtype":"init","session_id":"{UUID}"}}"#);
    let mut batch = vec![(1, init.into_bytes()), (2, sys.into_bytes())];
    batch.extend((3..).zip(fake_lines().into_iter().skip(1)));
    feed(&mut k, &t, batch);
    k.say("alice", &id, "s2", "turn two").unwrap();
    begin(&mut k, &id);
    // a queued input: it joins while turn two runs and starts when that ends
    k.say("alice", &id, "s3", "turn three").unwrap();
    let batch: Vec<_> = (100..).zip(fake_lines()).collect();
    feed(&mut k, &t, batch);
    begin(&mut k, &id);
    feed(&mut k, &t, (200..).zip(fake_lines()).collect());
    let all = entries(&mut k, &id);
    let mut live = live_indexes(&k, &o, from);
    live.sort();
    let mut read: Vec<u64> = all.iter().map(|e| e["i"].as_u64().unwrap()).collect();
    read.sort();
    let kinds: Vec<&str> = all.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(live, read, "{kinds:?}");
    let second = all
        .iter()
        .position(|e| e["body"]["content"][0]["text"] == "turn two")
        .unwrap();
    assert_eq!(all[second + 1]["kind"], "turn");
    // Each later user message goes out as an entry before its drive's running turn entry.
    // An awaiting-drive entry or the previous turn's completion may appear between them.
    let seen = live_items(&k, &o, from);
    for text in ["turn two", "turn three"] {
        let at = seen
            .iter()
            .position(|v| v["entry"]["body"]["content"][0]["text"] == text)
            .unwrap_or_else(|| panic!("{text:?} did not go out live: {seen:?}"));
        assert_eq!(
            seen[at]["type"], "entry",
            "{text:?} went out as {}",
            seen[at]
        );
        assert_eq!(seen[at]["entry"]["kind"], "message");
        assert_eq!(seen[at]["entry"]["body"]["role"], "user");
        let next = seen
            .iter()
            .skip(at + 1)
            .find(|v| {
                v["type"] == "entry"
                    && v["entry"]["kind"] == "turn"
                    && v["entry"]["body"]["state"] == "running"
            })
            .unwrap_or_else(|| panic!("no later running turn after {text:?}"));
        assert_eq!(next["type"], "entry", "after {text:?}: {next}");
        assert_eq!(next["entry"]["kind"], "turn", "after {text:?}: {next}");
        assert!(
            next["entry"]["i"].as_u64().unwrap() > seen[at]["entry"]["i"].as_u64().unwrap(),
            "after {text:?}: {next}"
        );
    }
}

/// The owner stream's `_meta.watane` items that carry an entry index, in the order pushed.
fn live_items(k: &K, owner: &str, from: usize) -> Vec<Value> {
    k.host.calls[from..]
        .iter()
        .filter_map(|c| match c {
            HostCall::Push { stream, value } if stream == owner => {
                let w = &value["_meta"]["watane"];
                (w["entry"]["i"].is_u64() || w["i"].is_u64()).then(|| w.clone())
            }
            _ => None,
        })
        .collect()
}

/// AC4: an idle turn that ends a running one carries its whole seconds, rounded.
#[test]
fn ac4_idle_turn_entry_carries_seconds() {
    // (ms the turn ran, its whole seconds rounded): 3 400 ms gives 3, 3 500 ms gives 4
    for (ms, seconds) in [(3400, 3), (3500, 4)] {
        let mut k = kernel();
        let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
        let intent = begin(&mut k, &id);
        k.host.now = 1000 + ms;
        let c = k
            .drive_claude_event("alice", &id, intent.turn, ProviderEvent::Ended)
            .unwrap();
        let last = entries(&mut k, &id).pop().unwrap();
        assert_eq!(last["kind"], "turn");
        assert_eq!(last["body"]["seconds"], seconds, "entry after {ms} ms");
        // the `turn` item carries it too
        let item = c.pushes.iter().find(|p| p.value["type"] == "turn").unwrap();
        assert_eq!(
            item.value["state"]["seconds"], seconds,
            "item after {ms} ms"
        );
    }
}

/// On the host, a reload while the fake `claude` was writing (its delta sent, the message not
/// finished) showed the status line "Working" until the message arrived, and the replay's `synced`
/// item was `{"type":"synced","through":39}`. 9.4: `writing` is true when a message was being
/// written at the attach; 18.3: such an attach shows "Writing…" until its entry arrives.
#[test]
#[ignore = "accepted S35 delta-only limit (TECHNICAL 9.4 `synced`): writing needs a write per delta-only call; use the named slow runs in AGENTS.md"]
fn regress_s35_attach_mid_message_says_writing() {
    let mut k = kernel();
    let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
    // This accepted-limit check concerns the numbered host stream path. Direct
    // start leaves no provider stream, so install the legacy seam explicitly.
    let t = "t1".to_string();
    let key = format!("stream/{t}");
    let bytes =
        serde_json::to_vec(&serde_json::json!({"session": id, "kind": "provider"})).unwrap();
    k.state.put(&key, bytes.clone()).unwrap();
    let mut r = Record::load(&mut k.state, &id).unwrap();
    r.add_stream(t.clone()).unwrap();
    r.bytes += (key.len() + bytes.len()) as u64;
    r.save(&mut k.state).unwrap();
    k.host.next_stream = 1;
    let Attached::Live { stream: _ } = k.attach("alice", &id, 0).unwrap().value else {
        panic!("not live");
    };
    let init = format!(r#"{{"type":"initialized","workspace":"{WS}"}}"#);
    let sys = format!(r#"{{"type":"system","subtype":"init","session_id":"{UUID}"}}"#);
    let delta = fake_lines()[1].clone();
    assert!(String::from_utf8_lossy(&delta).contains("text_delta"));
    k.provider_lines(
        &t,
        vec![(1, init.into_bytes()), (2, sys.into_bytes()), (3, delta)],
    )
    .unwrap();
    let from = k.host.calls.len();
    let Attached::Live { stream: o2 } = k.attach("alice", &id, 0).unwrap().value else {
        panic!("not live");
    };
    let synced: Vec<Value> = k.host.calls[from..]
        .iter()
        .filter_map(|c| match c {
            HostCall::Push { stream, value } if *stream == o2 => {
                let w = &value["_meta"]["watane"];
                (w["type"] == "synced").then(|| w.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(synced.len(), 1, "one synced item: {synced:?}");
    assert_eq!(
        synced[0]["writing"],
        Value::Bool(true),
        "attached mid-message, synced was {}",
        synced[0]
    );
}
