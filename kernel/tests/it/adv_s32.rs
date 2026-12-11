//! Adversary, S32: attacks on the wrapper's stream routing and numbered batches (TECHNICAL 2.1, 9.4, 14).

use agent_kernel::active::Slots;
use agent_kernel::*;
use serde_json::json;

type K = Kernel<MemState, FakeHost>;

fn kernel() -> K {
    let mut st = MemState::new();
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

fn claude_kernel() -> K {
    let mut k = kernel();
    k.state
        .put(
            "profile/p",
            br#"{"mode":"manual","tools":["Read"],"max-turns":20}"#.to_vec(),
        )
        .unwrap();
    crate::fixture_access::put(&mut k.state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    k
}

// Numbered provider callbacks remain a compatibility seam. A direct drive does not create
// `stream/t1`, so these adversarial tests install that old stream explicitly.
fn legacy_provider(k: &mut K, id: &str) {
    let bytes = serde_json::to_vec(&json!({"session": id, "kind": "provider"})).unwrap();
    k.state.put("stream/t1", bytes.clone()).unwrap();
    let mut rec = Record::load(&mut k.state, id).unwrap();
    rec.add_stream("t1".into()).unwrap();
    rec.bytes += ("stream/t1".len() + bytes.len()) as u64;
    rec.save(&mut k.state).unwrap();
    k.host.next_stream = 1;
}

fn started_legacy(k: &mut K) -> (String, String, String) {
    let id = k
        .start("alice", "k1", "p", "{}", r#"[{"type":"text","text":"hi"}]"#)
        .unwrap()
        .value;
    k.drive_begin("alice", &id).unwrap();
    legacy_provider(k, &id);
    let owner = match k.attach("alice", &id, 0).unwrap().value {
        Attached::Live { stream } => stream,
        other => panic!("{other:?}"),
    };
    (id, owner, "t1".into())
}

/// A full owner stream must not defer an ended callback that cannot be replayed. The legacy
/// provider key and slot go away, and the turn leaves running/waiting.
#[test]
fn adv_s32_ended_on_a_full_owner_stream_is_not_lost() {
    let mut k = claude_kernel();
    let (id, o, t) = started_legacy(&mut k);
    k.host.full.insert(o.clone());
    let r = k.provider_item(&t, ProviderEvent::Ended).unwrap().value;
    let rec = Record::load(&mut k.state, &id).unwrap();
    assert!(
        r != SinkOutcome::Defer
            && k.state.get(&format!("stream/{t}")).is_none()
            && Slots::load(&mut k.state).provider == 0
            && !matches!(rec.turn, Turn::Running { .. } | Turn::Waiting { .. }),
        "ended answered {r:?}; the stream key stays: {}; provider slots {}; turn {:?}",
        k.state.get(&format!("stream/{t}")).is_some(),
        Slots::load(&mut k.state).provider,
        rec.turn
    );
}

/// S32-fix1 (validator): the wrapper's entry `provider_ended` on a full owner stream closes that
/// stream `lagging` and takes its `live/` key (9.4, outside an item call), and still applies the
/// end: the turn is settled and the turn change is in the transcript, for the page that
/// reattaches after its last index.
#[test]
fn validator_s32_fix1_ended_closes_a_full_owner_stream_lagging() {
    let mut k = claude_kernel();
    let (id, o, t) = started_legacy(&mut k);
    let last = Record::load(&mut k.state, &id).unwrap().next_index;
    k.host.full.insert(o.clone());
    let c = k.provider_ended(&t).unwrap();
    assert!(!c.pushes.is_empty(), "the end has pushes");
    assert!(k.host.calls.contains(&HostCall::Close {
        stream: o.clone(),
        outcome: Outcome::Lagging
    }));
    assert!(k.state.get(&format!("live/{id}")).is_none());
    let rec = Record::load(&mut k.state, &id).unwrap();
    assert!(rec.live.is_none() && !rec.streams.contains(&o));
    assert!(rec.next_index > last, "the end's turn entry is stored");
    assert!(k.state.get(&format!("stream/{t}")).is_none());
}
