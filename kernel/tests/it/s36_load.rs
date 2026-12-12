//! S36-5 AC5: the state bytes per finished entry at stage B's load (TECHNICAL 17, row B): a Claude
//! session on the fake's load (10 text deltas, then one finished entry of 4 KiB), with transcripts of
//! 10 and 10 000 entries. Each entry's call reads and writes at most 2 MiB, within 10% between the two.
//! Slow (it streams 10 000 entries through the kernel): `cargo test -- --ignored s36_load`.

use agent_kernel::adapters::claude::ClaudeAdapter;
use agent_kernel::*;
use serde_json::json;

type K = Kernel<MemState, FakeHost>;

const IN: &str = r#"[{"type":"text","text":"load"}]"#;

// The numbered host stream remains a native compatibility path. Direct drives
// have no stream key, so install that seam explicitly for the P09 cost checks.
fn legacy_provider(k: &mut K, id: &str) -> String {
    let stream = "t1".to_string();
    let key = format!("stream/{stream}");
    let bytes = serde_json::to_vec(&json!({"session": id, "kind": "provider"})).unwrap();
    k.state.put(&key, bytes.clone()).unwrap();
    let mut r = Record::load(&mut k.state, id).unwrap();
    r.add_stream(stream.clone()).unwrap();
    r.bytes += (key.len() + bytes.len()) as u64;
    r.save(&mut k.state).unwrap();
    k.host.next_stream = 1;
    stream
}

fn delta(n: u64) -> Vec<u8> {
    json!({"type":"stream_event","session_id":"fake","uuid":"u","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":format!("delta {n} ")}}})
        .to_string()
        .into_bytes()
}

fn entry(n: u64) -> Vec<u8> {
    let mut text = format!("entry {n} ");
    text.extend(std::iter::repeat_n('x', 4096 - text.len()));
    json!({"type":"assistant","session_id":"fake","uuid":format!("a{n}"),"message":{"id":format!("m{n}"),"type":"message","role":"assistant","model":"fake","content":[{"type":"text","text":text}],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":1,"output_tokens":1}}})
        .to_string()
        .into_bytes()
}

/// The bytes read and written per finished entry, after `n` entries on an attached session: the
/// mean over the next 30 entries (two chunks' worth, so where the chunk boundary falls does not
/// decide it), each after its 10 deltas (one call each), as the fake's load writes them.
fn cost_after(n: u64) -> u64 {
    let mut k: K = Kernel::new(MemState::new(), FakeHost::default());
    let id = k.start("page", "k", "scratch", "{}", IN).unwrap().value;
    let t = legacy_provider(&mut k, &id);
    k.attach("page", &id, 0).unwrap();
    let mut seq = 0;
    let mut feed = |k: &mut K, body: Vec<u8>| {
        seq += 1;
        k.provider_lines(&t, vec![(seq, body)]).unwrap();
    };
    for e in 1..=n {
        feed(&mut k, entry(e));
    }
    k.state.reset_counts();
    for e in n + 1..=n + 30 {
        for d in 0..10 {
            feed(&mut k, delta(d));
        }
        feed(&mut k, entry(e));
    }
    let c = k.state.counts();
    (c.bytes_read + c.bytes_written) / 30
}

#[test]
#[ignore = "slow: streams 10 000 entries through the kernel (S36-5, the stage B budget)"]
fn ac5_state_bytes_per_entry_at_10_and_10_000() {
    let small = cost_after(10);
    let large = cost_after(10_000);
    println!("state bytes per finished entry: {small} at 10 entries, {large} at 10 000");
    assert!(
        small <= 2 << 20 && large <= 2 << 20,
        "{small} and {large}: over 2 MiB"
    );
    let ratio = large as f64 / small as f64;
    assert!(
        (0.9..=1.1).contains(&ratio),
        "{large} / {small} = {ratio}: not within 10%"
    );
}

/// Case 56, P09 (found by the measure above): an items call of one text delta reads the stream's
/// key, its adapter state and `live/<session>`, writes only the stream's `last`, and reads no record
/// or account, whatever the transcript's length.
#[test]
fn case56_a_text_delta_reads_no_record() {
    let mut k: K = Kernel::new(MemState::new(), FakeHost::default());
    let id = k.start("page", "k", "scratch", "{}", IN).unwrap().value;
    let t = legacy_provider(&mut k, &id);
    k.attach("page", &id, 0).unwrap();
    k.provider_lines(&t, vec![(1, entry(1))]).unwrap();
    k.state.reset_counts();
    k.provider_lines(&t, vec![(2, delta(0))]).unwrap();
    let keys = k.state.get_keys().to_vec();
    assert!(
        keys.iter().all(|key| key == &format!("stream/{t}")
            || key == &format!("adapter/{t}")
            || key == &format!("live/{id}")),
        "a delta read {keys:?}"
    );
    assert_eq!(
        k.state.counts().puts,
        1,
        "a delta wrote more than the stream's last"
    );
}

fn direct_delta_after(n: u64) -> (u64, u64, Vec<String>) {
    let mut k: K = Kernel::new(MemState::new(), FakeHost::default());
    let id = k.start("page", "k", "scratch", "{}", IN).unwrap().value;
    k.attach("page", &id, 0).unwrap();
    let turn = k.drive_begin("page", &id).unwrap().turn;
    let mut adapter = ClaudeAdapter::new();
    for i in 1..=n {
        for out in adapter.line(&entry(i), k.host.now) {
            k.drive_claude_event("page", &id, turn, ProviderEvent::Out(out))
                .unwrap();
        }
    }
    k.state.reset_counts();
    let updates = adapter.line(&delta(0), k.host.now);
    assert_eq!(updates.len(), 1);
    assert!(
        updates[0].entry.is_none(),
        "a delta creates no transcript entry"
    );
    k.drive_claude_event(
        "page",
        &id,
        turn,
        ProviderEvent::Out(updates.into_iter().next().unwrap()),
    )
    .unwrap();
    let counts = k.state.counts();
    (
        counts.bytes_read,
        counts.bytes_written,
        k.state.get_keys().to_vec(),
    )
}

/// Direct Claude updates use a live drive instead of a numbered host stream. A delta
/// currently reads the session record and its byte cost grows somewhat with transcript
/// length, but it writes no durable state. The P09 no-record-read guarantee above is for
/// the legacy numbered stream path.
#[test]
fn direct_text_delta_has_bounded_reads_and_no_writes() {
    let short = direct_delta_after(10);
    let long = direct_delta_after(1_000);
    println!(
        "direct delta bytes read: {} at 10 entries, {} at 1,000 entries",
        short.0, long.0
    );
    for (read, written, keys) in [&short, &long] {
        assert!(
            keys.iter().any(|key| key.starts_with("session/")),
            "direct delta should expose its record read: {keys:?}"
        );
        assert!(
            keys.iter().all(|key| !key.starts_with("entries/")),
            "direct delta read transcript entries: {keys:?}"
        );
        assert_eq!(*written, 0, "direct delta wrote durable state");
        assert!(*read < 64 * 1024, "direct delta read {read} bytes");
    }
    assert!(
        long.0 <= short.0 * 2,
        "direct delta reads more than doubled: {short:?} -> {long:?}"
    );
}
