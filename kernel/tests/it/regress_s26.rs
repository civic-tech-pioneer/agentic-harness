//! S26 continuation regression under the direct-drive ABI. An outside `say` or a replacement
//! attachment must not stall a claimed provider turn. The wrapper's live-reader backpressure and
//! `lagging` close still require a served C5 test: native snapshots have no reader buffer.

use agent_kernel::active::Slots;
use agent_kernel::adapters::unknown;
use agent_kernel::*;
use serde_json::{json, Value};

type K = Kernel<MemState, FakeHost>;

const P: &str = r#"{"mode":"manual","tools":["Read"],"max-turns":20}"#;
const IN: &str = r#"[{"type":"text","text":"hi"}]"#;

fn kernel() -> K {
    let mut st = MemState::new();
    st.put("profile/p", P.as_bytes().to_vec()).unwrap();
    crate::fixture_access::put(&mut st, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    Kernel::new(
        st,
        FakeHost {
            generation: 1,
            now: 1000,
            ..FakeHost::default()
        },
    )
}

fn active() -> (K, String, u64) {
    let mut k = kernel();
    let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    (k, id, turn)
}

fn emit(k: &mut K, id: &str, turn: u64, event: &str) -> u64 {
    let call = k
        .drive_claude_event(
            "alice",
            id,
            turn,
            ProviderEvent::Out(unknown(json!({"event": event}))),
        )
        .unwrap();
    let entries: Vec<_> = call
        .pushes
        .iter()
        .filter(|p| p.value["type"] == "entry")
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].session, id);
    entries[0].value["entry"]["i"].as_u64().unwrap()
}

fn replay_indexes(k: &mut K, id: &str, after: u64) -> Vec<u64> {
    k.attach_snapshot("alice", id, after)
        .unwrap()
        .replay
        .iter()
        .map(|entry| {
            serde_json::from_str::<Value>(entry).unwrap()["i"]
                .as_u64()
                .unwrap()
        })
        .collect()
}

#[test]
fn regress_s26_outside_say_does_not_stall_the_direct_provider() {
    let (mut k, id, turn) = active();
    let before = k.attach_snapshot("alice", &id, 0).unwrap().through;
    let first = emit(&mut k, &id, turn, "first");
    assert_eq!(first, before + 1);
    k.say("alice", &id, "q1", IN).unwrap();
    let second = emit(&mut k, &id, turn, "second");
    assert!(second > first);
    let replay = replay_indexes(&mut k, &id, before);
    assert_eq!(replay.iter().filter(|i| **i == first).count(), 1);
    assert_eq!(replay.iter().filter(|i| **i == second).count(), 1);
    assert_eq!(k.queued("alice", &id).unwrap().len(), 1);
    let rec = Record::load(&mut k.state, &id).unwrap();
    assert!(rec.drive_active);
    assert_eq!(rec.drive_turn, turn);
}

#[test]
fn regress_s26_replacement_snapshot_does_not_stall_the_direct_provider() {
    let (mut k, id, turn) = active();
    let before = k.attach_snapshot("alice", &id, 0).unwrap().through;
    let first = emit(&mut k, &id, turn, "first");
    let replaced = k.attach_snapshot("alice", &id, before).unwrap();
    assert_eq!(replaced.through, first);
    assert_eq!(replay_indexes(&mut k, &id, before), [first]);
    let second = emit(&mut k, &id, turn, "second");
    assert_eq!(second, first + 1);
    assert_eq!(replay_indexes(&mut k, &id, replaced.through), [second]);
    assert!(replay_indexes(&mut k, &id, second).is_empty());
    let rec = Record::load(&mut k.state, &id).unwrap();
    assert!(rec.drive_active);
    assert_eq!(rec.drive_turn, turn);
}
