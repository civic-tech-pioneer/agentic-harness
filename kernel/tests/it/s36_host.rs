//! S36-4: what the stage B run on watane's host found, each at the lowest level that shows it.

use agent_kernel::adapters::claude::{facts, Fact};
use serde_json::json;

/// A `system/init` whose `session_id` is not a uuid (dev's fake `claude` says `fake-session`) keeps
/// no Claude session: host 19.3 refuses a `resume` that is not a uuid (`bad-launch`), so Continue
/// after a restart would be refused for good; with none kept, the next launch starts a new one.
#[test]
fn s36_4_a_session_id_that_is_not_a_uuid_is_not_kept() {
    let line =
        |id: &str| json!({"type":"system","subtype":"init","session_id":id,"cwd":"/w"}).to_string();
    let kept = |id: &str| {
        facts(line(id).as_bytes())
            .into_iter()
            .any(|f| matches!(f, Fact::Session(_)))
    };
    assert!(!kept("fake-session"));
    assert!(!kept("5b1f0a52-3c1e-4c53-9d0e-7a1d3f6c2b1"));
    assert!(!kept("5b1f0a52-3c1e-4c53-9d0e-7a1d3f6c2b11-0"));
    assert!(!kept("5b1f0a52x3c1e-4c53-9d0e-7a1d3f6c2b11"));
    assert!(kept("5b1f0a52-3c1e-4c53-9d0e-7a1d3f6c2b11"));
    assert!(kept("5B1F0A52-3C1E-4C53-9D0E-7A1D3F6C2B11"));
}

mod owed_idle {
    use agent_kernel::adapters::Out;
    use agent_kernel::*;

    type K = Kernel<MemState, FakeHost>;

    fn started() -> (K, String, u64) {
        let mut k: K = Kernel::new(MemState::new(), FakeHost::default());
        let id = k
            .start(
                "page",
                "k",
                "scratch",
                "{}",
                r#"[{"type":"text","text":"go"}]"#,
            )
            .unwrap()
            .value;
        let turn = k.drive_begin("page", &id).unwrap().turn;
        (k, id, turn)
    }

    fn late_idle(k: &mut K, id: &str, ended_turn: u64) {
        let before = turns(k, id);
        let late_result = k.drive_claude_event(
            "page",
            id,
            ended_turn,
            ProviderEvent::Out(Out {
                idle: true,
                ..Out::default()
            }),
        );
        assert_eq!(late_result.unwrap_err().code(), "busy");
        let refused = k.drive_claude_event(
            "page",
            id,
            ended_turn,
            ProviderEvent::Turn(Turn::Idle {
                stop: Stop::Completed,
                seconds: None,
                tools: None,
                tokens: None,
            }),
        );
        assert_eq!(refused.unwrap_err().code(), "busy");
        assert_eq!(turns(k, id), before, "late provider idle wrote a turn");
    }

    fn turns(k: &mut K, id: &str) -> Vec<String> {
        k.read("page", id, 0, None, 256)
            .unwrap()
            .entries
            .iter()
            .map(|e| serde_json::from_str::<serde_json::Value>(e).unwrap())
            .filter(|e| e["kind"] == "turn")
            .map(|e| e["body"].to_string())
            .collect()
    }

    /// Stop ends the driven turn `idle {interrupted}` at once; a late provider
    /// idle for that turn is rejected and writes no second turn entry.
    #[test]
    fn s36_4_the_idle_of_an_interrupted_turn_ends_nothing_more() {
        let (mut k, id, turn) = started();
        k.interrupt("page", &id, None).unwrap();
        let n = turns(&mut k, &id).len();
        late_idle(&mut k, &id, turn);
        let after = turns(&mut k, &id);
        assert_eq!(after.len(), n, "a turn entry after Stop: {after:?}");
        assert!(after.last().unwrap().contains("interrupted"));
        // The next input is claimed by a new drive, and only that drive may end it.
        k.say("page", &id, "k2", r#"[{"type":"text","text":"again"}]"#)
            .unwrap();
        let next = k.drive_begin("page", &id).unwrap().turn;
        assert_eq!(next, turn + 1);
        k.drive_end("page", &id, next, DriveOutcome::Completed)
            .unwrap();
        let last = turns(&mut k, &id);
        assert!(last.last().unwrap().contains("completed"), "{last:?}");
    }

    /// Stop and send: the old turn's late idle cannot end a replacement drive.
    #[test]
    fn s36_4_the_late_idle_does_not_end_the_replacement() {
        let (mut k, id, turn) = started();
        k.interrupt("page", &id, Some(r#"[{"type":"text","text":"instead"}]"#))
            .unwrap();
        assert_eq!(k.queued("page", &id).unwrap().len(), 1);
        let replacement = k.drive_begin("page", &id).unwrap().turn;
        assert_eq!(replacement, turn + 1);
        late_idle(&mut k, &id, turn);
        let rec = Record::load(&mut k.state, &id).unwrap();
        assert!(
            rec.turn.is_active(),
            "the replacement's turn ended: {:?}",
            rec.turn
        );
        assert!(rec.drive_active);
        k.drive_end("page", &id, replacement, DriveOutcome::Completed)
            .unwrap();
        let rec = Record::load(&mut k.state, &id).unwrap();
        assert!(!rec.turn.is_active());
        assert!(!rec.drive_active);
    }
}
