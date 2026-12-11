use agent_kernel::active::Slots;
use agent_kernel::{DriveOutcome, FakeHost, Kernel, MemState, ProviderEvent, State};
use serde_json::Value;

#[test]
fn s424_6_later_claude_drive_resumes_the_recorded_model_session() {
    let mut state = MemState::new();
    state
        .put("profile/p", br#"{"mode":"manual","tools":[]}"#.to_vec())
        .unwrap();
    crate::fixture_access::put(&mut state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut state)
    .unwrap();
    let mut kernel = Kernel::new(
        state,
        FakeHost {
            generation: 1,
            now: 1_000,
            ..FakeHost::default()
        },
    );
    let id = kernel
        .start("alice", "first", "p", "{}", "hello")
        .unwrap()
        .value;
    let first = kernel.drive_begin("alice", &id).unwrap();
    kernel
        .drive_claude_event(
            "alice",
            &id,
            first.turn,
            ProviderEvent::ClaudeSession("model-uuid".into()),
        )
        .unwrap();
    kernel
        .drive_end("alice", &id, first.turn, DriveOutcome::Completed)
        .unwrap();
    kernel.say("alice", &id, "second", "again").unwrap();
    let later = kernel.drive_begin("alice", &id).unwrap();
    let launch: Value = serde_json::from_str(later.launch.as_deref().unwrap()).unwrap();
    assert_eq!(launch["session"]["resume"], "model-uuid");
}
