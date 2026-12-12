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

#[test]
fn s424_6_claude_drive_reserves_and_releases_provider_capacity() {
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
    kernel.limits.provider = 1;
    let one = kernel
        .start("alice", "one", "p", "{}", "first")
        .unwrap()
        .value;
    let two = kernel
        .start("alice", "two", "p", "{}", "second")
        .unwrap()
        .value;
    let first = kernel.drive_begin("alice", &one).unwrap();
    assert_eq!(Slots::load(&mut kernel.state).provider, 1);
    assert!(kernel.drive_begin("alice", &two).is_err());
    kernel
        .drive_end("alice", &one, first.turn, DriveOutcome::Completed)
        .unwrap();
    assert_eq!(Slots::load(&mut kernel.state).provider, 0);
    kernel.drive_begin("alice", &two).unwrap();
}

#[test]
fn s424_6_stop_and_cancel_release_claude_drive_capacity() {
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
    kernel.limits.provider = 1;
    let one = kernel
        .start("alice", "one", "p", "{}", "first")
        .unwrap()
        .value;
    let two = kernel
        .start("alice", "two", "p", "{}", "second")
        .unwrap()
        .value;
    kernel.drive_begin("alice", &one).unwrap();
    kernel.interrupt("alice", &one, None).unwrap();
    assert_eq!(Slots::load(&mut kernel.state).provider, 0);
    kernel.drive_begin("alice", &two).unwrap();
    kernel.cancel("alice", &two).unwrap();
    assert_eq!(Slots::load(&mut kernel.state).provider, 0);
}

#[test]
fn s424_6_provider_completion_and_deadline_release_capacity() {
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
    kernel.limits.provider = 1;
    kernel.limits.turn_deadline_ms = 1_000;
    let one = kernel
        .start("alice", "one", "p", "{}", "first")
        .unwrap()
        .value;
    let two = kernel
        .start("alice", "two", "p", "{}", "second")
        .unwrap()
        .value;
    let first = kernel.drive_begin("alice", &one).unwrap();
    kernel
        .drive_claude_event(
            "alice",
            &one,
            first.turn,
            ProviderEvent::Turn(Default::default()),
        )
        .unwrap();
    assert_eq!(Slots::load(&mut kernel.state).provider, 0);
    kernel.drive_begin("alice", &two).unwrap();
    kernel.host.now = 2_000;
    kernel.host.firing_origin = Some("alice".into());
    kernel.timer(&format!("s/{two}"));
    assert_eq!(Slots::load(&mut kernel.state).provider, 0);
}
