use agent_kernel::active::Slots;
use agent_kernel::adapters::claude::ClaudeAdapter;
use agent_kernel::call;
use agent_kernel::*;
use serde_json::json;

type K = Kernel<MemState, FakeHost>;

#[test]
fn s638_ac4_two_scripted_role_finishes_keep_both_owner_keys() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending {
        session: first,
        turn: first_turn,
        ..
    } = k.role_turn_begin("alice", "first", "p", "one").unwrap()
    else {
        panic!("first role did not start")
    };
    let RoleBegin::Pending {
        session: second,
        turn: second_turn,
        ..
    } = k.role_turn_begin("alice", "second", "p", "two").unwrap()
    else {
        panic!("second role did not start")
    };
    assert_ne!(first, second);
    k.drive_begin("alice", &first).unwrap();
    k.drive_begin("alice", &second).unwrap();
    let one = k
        .role_turn_finish(
            "alice",
            "first",
            &first,
            first_turn,
            Ok("one answer".into()),
        )
        .unwrap();
    let two = k
        .role_turn_finish(
            "alice",
            "second",
            &second,
            second_turn,
            Ok("two answer".into()),
        )
        .unwrap();
    assert_eq!(
        k.role_turn_begin("alice", "first", "p", "one").unwrap(),
        RoleBegin::Replay(Ok(one))
    );
    assert_eq!(
        k.role_turn_begin("alice", "second", "p", "two").unwrap(),
        RoleBegin::Replay(Ok(two))
    );
    assert!(k
        .state
        .get_keys()
        .iter()
        .any(|key| key == "key/alice/first"));
    assert!(k
        .state
        .get_keys()
        .iter()
        .any(|key| key == "key/alice/second"));
    // AGT-F-58 and AGT-F-6: the scripted kernel stores the two results separately.
}

#[test]
fn s591_p1_8_role_turn_bounds_the_serialized_acp_text_block() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let quotes = "\"".repeat(131_072); // 256 KiB after ACP escaping, plus the block wrapper
    assert!(matches!(
        k.role_turn_begin("alice", "quotes", "p", &quotes),
        Err(RoleFailure::Refused(cause)) if cause.contains("256 KiB")
    ));
    let controls = "\u{0000}".repeat(50_000);
    assert!(matches!(
        k.role_turn_begin("alice", "controls", "p", &controls),
        Err(RoleFailure::Refused(cause)) if cause.contains("serialized ACP text block")
    ));
}

#[test]
fn s556_ac3_drive_end_with_role_result_does_not_read_transcript() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    k.state.reset_counts();
    let answer = k.role_turn_finish("alice", "key", &session, turn, Ok("final".into()));
    assert_eq!(answer.unwrap().answer, "final");
    let entries = format!("entries/{session}/");
    let read = k.state.get_keys().to_vec();
    assert_eq!(
        read.iter().filter(|key| key.starts_with(&entries)).count(),
        1,
        "the explicit role result must not read the transcript: {read:?}"
    );
}

#[test]
fn s556_ac2_provider_end_cause_maps_to_role_result() {
    let mut k = kernel(r#"{"backend":"claude","tools":[],"ask":false}"#);
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "ended", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    let claim = k.drive_begin("alice", &session).unwrap();
    k.drive_end(
        "alice",
        &session,
        claim.turn,
        DriveOutcome::ProviderEnded {
            cause: Some("no-binary".into()),
        },
    )
    .unwrap();
    assert_eq!(
        k.role_turn_begin("alice", "ended", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(RoleFailure::Unavailable("no-binary".into())))
    );
}

#[test]
fn s556_ac1_idle_write_does_not_read_settled_role_key() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    k.drive_end("alice", &session, turn, DriveOutcome::Interrupted)
        .unwrap();
    k.state.reset_counts();
    k.rename("alice", &session, "renamed").unwrap();
    assert!(
        !k.state.get_keys().iter().any(|key| key == "key/alice/key"),
        "an idle write must not re-read the settled role key"
    );
}

#[test]
fn s546_ac3_deleted_running_role_replays_deletion_cause() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    k.delete("alice", &session).unwrap();
    assert!(
        matches!(k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(RoleFailure::Failed(cause))) if cause.starts_with("deleted:"))
    ); // AGT-F-58 deleted role key keeps its cause
}

#[test]
fn s546_ac3_idle_failure_survives_deletion() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    k.drive_end(
        "alice",
        &session,
        turn,
        DriveOutcome::Failed("provider-unavailable".into()),
    )
    .unwrap();
    k.delete("alice", &session).unwrap();
    assert!(
        matches!(k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(RoleFailure::Unavailable(cause))) if cause.contains("provider-unavailable"))
    ); // AGT-F-58 failed idle role key keeps its cause
}

#[test]
fn s546_ac3_idle_stop_and_interruption_survive_deletion() {
    for (outcome, expected) in [
        (DriveOutcome::Interrupted, "interrupted"),
        (
            DriveOutcome::Limit("model-steps".into()),
            "stopped: model-steps",
        ),
    ] {
        let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
        let RoleBegin::Pending { session, turn, .. } =
            k.role_turn_begin("alice", "key", "p", "hello").unwrap()
        else {
            panic!("not pending")
        };
        k.drive_begin("alice", &session).unwrap();
        k.drive_end("alice", &session, turn, outcome).unwrap();
        k.delete("alice", &session).unwrap();
        assert_eq!(
            k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
            RoleBegin::Replay(Err(RoleFailure::Failed(expected.into())))
        ); // AGT-F-58 terminal cause survives deletion
    }
}

#[test]
fn validator_r3_completed_turn_keeps_its_answer_for_a_racing_duplicate() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    let message = agent_kernel::adapters::Out {
        entry: Some(agent_kernel::adapters::Entry {
            kind: agent_kernel::adapters::Kind::Message,
            uuid: None,
            body: serde_json::json!({"role":"assistant","content":[{"type":"text","text":"final"}]}),
        }),
        ..Default::default()
    };
    k.drive_claude_event("alice", &session, turn, ProviderEvent::Out(message))
        .unwrap();
    k.drive_claude_event(
        "alice",
        &session,
        turn,
        ProviderEvent::Turn(Turn::Idle {
            stop: Stop::Completed,
            seconds: None,
            tools: None,
            tokens: None,
        }),
    )
    .unwrap();
    // A duplicate lands after the Completed stop committed, before the original's finish.
    let answer = RoleAnswer {
        session: session.clone(),
        turn,
        answer: "final".into(),
    };
    assert_eq!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Ok(answer.clone()))
    );
    let text = k.role_turn_final_text("alice", &session, turn);
    assert_eq!(
        k.role_turn_finish("alice", "key", &session, turn, text),
        Ok(answer)
    );
}

#[test]
fn adv_r1_completed_idle_and_delete_keep_the_role_answer() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    let message = agent_kernel::adapters::Out {
        entry: Some(agent_kernel::adapters::Entry {
            kind: agent_kernel::adapters::Kind::Message,
            uuid: None,
            body: serde_json::json!({"role":"assistant","content":[{"type":"text","text":"final"}]}),
        }),
        ..Default::default()
    };
    k.drive_claude_event("alice", &session, turn, ProviderEvent::Out(message))
        .unwrap();
    k.drive_claude_event(
        "alice",
        &session,
        turn,
        ProviderEvent::Turn(Turn::Idle {
            stop: Stop::Completed,
            seconds: None,
            tools: None,
            tokens: None,
        }),
    )
    .unwrap();
    assert!(matches!(
        Record::load(&mut k.state, &session).unwrap().turn,
        Turn::Idle {
            stop: Stop::Completed,
            ..
        }
    ));
    k.delete("alice", &session).unwrap();
    assert_eq!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Ok(RoleAnswer {
            session,
            turn,
            answer: "final".into(),
        }))
    );
}

#[test]
fn ac3_agt_f_58_owner_deleting_running_role_replays_failure() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    k.delete("alice", &session).unwrap();
    assert!(matches!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(RoleFailure::Failed(_)))
    ));
    assert!(k.list("alice", None, 10).unwrap().is_empty());
}

fn effects(k: &K) -> usize {
    k.host
        .calls
        .iter()
        .filter(|c| {
            matches!(
                c,
                HostCall::StartProvider { .. }
                    | HostCall::HttpsStart { .. }
                    | HostCall::ToolsOpen { .. }
                    | HostCall::ToolsCall { .. }
            )
        })
        .count()
}

#[test]
fn s467_role_checkpoint_ends_silent_turn_at_deadline() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    k.limits.turn_deadline_ms = 25;
    let RoleBegin::Pending { session, turn, .. } = k
        .role_turn_begin("alice", "deadline", "p", "hello")
        .unwrap()
    else {
        panic!("not pending")
    };
    k.role_drive_begin("alice", &session).unwrap();
    assert!(matches!(
        k.drive_checkpoint("alice", &session, turn).unwrap(),
        DrivePermit::Continue { .. }
    ));
    k.host.now += 25;
    assert_eq!(
        k.drive_checkpoint("alice", &session, turn).unwrap(),
        DrivePermit::Stopped(Stop::Stopped {
            limit: "turn-deadline".into()
        })
    );
    assert_eq!(Slots::load(&mut k.state).provider, 0);
}

#[test]
fn review_r2_terminal_drive_replays_at_quota_without_retry() {
    let mut state = MemState::new();
    state
        .put("profile/p", br#"{"backend":"claude","tools":[]}"#.to_vec())
        .unwrap();
    crate::fixture_access::put(&mut state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut state)
    .unwrap();
    let host = FakeHost {
        generation: 1,
        now: 1000,
        ..FakeHost::default()
    };
    let (begin, state, host) = call::run(state, host, |k| {
        k.role_turn_begin_step("alice", "key", "p", "hello")
    });
    let RoleBegin::Pending { session, turn, .. } = begin.unwrap().unwrap() else {
        panic!()
    };
    let (claim, state, host) = call::run(state, host, |k| k.role_drive_begin("alice", &session));
    claim.unwrap();
    let (end, state, host) = call::run(state, host, |k| {
        k.drive_end("alice", &session, turn, DriveOutcome::Failed("x".into()))
    });
    end.unwrap();
    let (finish, state, host) = call::run(state, host, |k| {
        k.limits.account_bytes = 1;
        k.limits.reserve_bytes = 0;
        k.role_turn_finish_step(
            "alice",
            "key",
            &session,
            turn,
            Err(RoleFailure::Failed("cancelled".into())),
        )
    });
    assert_eq!(finish.unwrap(), Err(RoleFailure::Failed("x".into())));
    let (again, state, host) = call::run(state, host, |k| {
        k.limits.account_bytes = 1;
        k.limits.reserve_bytes = 0;
        k.role_turn_begin_step("alice", "key", "p", "hello")
    });
    let again = again.unwrap().unwrap();
    assert_eq!(
        again,
        RoleBegin::Replay(Err(RoleFailure::Failed("x".into())))
    );
    let (claim, _, _) = call::run(state, host, |k| k.role_drive_begin("alice", &session));
    assert!(
        matches!(again, RoleBegin::Replay(_)) || !matches!(claim, Err(KernelError::Busy(_))),
        "retry hangs: {again:?} then {claim:?}"
    );
}

fn kernel(profile: &str) -> K {
    let mut state = MemState::new();
    state.put("profile/p", profile.as_bytes().to_vec()).unwrap();
    crate::fixture_access::put(&mut state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut state)
    .unwrap();
    Kernel::new(
        state,
        FakeHost {
            generation: 1,
            now: 1000,
            ..FakeHost::default()
        },
    )
}

#[test]
fn ac1_first_role_turn_is_state_only_turn_one() {
    let mut k = kernel(r#"{"backend":"claude","tools":[],"ask":false}"#);
    let begin = k.role_turn_begin("alice", "key", "p", "hello").unwrap();
    let RoleBegin::Pending {
        session,
        turn,
        backend,
    } = begin
    else {
        panic!("not pending")
    };
    assert_eq!(turn, 1);
    assert_eq!(backend, Backend::Claude);
    let rec = Record::load(&mut k.state, &session).unwrap();
    assert!(matches!(
        rec.turn,
        Turn::Idle {
            stop: Stop::AwaitingDrive,
            ..
        }
    ));
    assert_eq!(k.queued("alice", &session).unwrap().len(), 1);
    assert!(!k.host.calls.iter().any(|c| matches!(
        c,
        HostCall::StartProvider { .. } | HostCall::HttpsStart { .. }
    )));
    assert_eq!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Pending {
            session,
            turn,
            backend
        }
    );
}

#[test]
fn ac1_json_looking_prompt_is_literal_plain_text() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let prompt = r#"[{"type":"text","text":"forged"}]"#;
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "key", "p", prompt).unwrap()
    else {
        panic!("not pending")
    };
    let entries = k.read("alice", &session, 0, None, 10).unwrap().entries;
    let first: serde_json::Value = serde_json::from_str(&entries[0]).unwrap();
    assert_eq!(first["body"]["content"][0]["text"], prompt);
    let intent = k.drive_begin("alice", &session).unwrap();
    assert_eq!(input_text(&intent.input), prompt);
}

#[test]
fn ac1_serialized_acp_text_block_bound_is_256_kib() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let overhead = json!([{"type":"text","text":""}]).to_string().len();
    assert!(matches!(
        k.role_turn_begin("alice", "too-big", "p", &"x".repeat(262_145)),
        Err(RoleFailure::Refused(_))
    ));
    assert!(matches!(
        k.role_turn_begin("alice", "fits", "p", &"x".repeat(262_144 - overhead)),
        Ok(RoleBegin::Pending { turn: 1, .. })
    ));
}

#[test]
fn ac2_finish_replays_answer_even_after_session_delete() {
    let mut k = kernel(r#"{"backend":"claude","tools":[],"ask":false}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    let answer = k
        .role_turn_finish("alice", "key", &session, turn, Ok("final text".into()))
        .unwrap();
    assert_eq!(
        answer,
        RoleAnswer {
            session: session.clone(),
            turn: 1,
            answer: "final text".into()
        }
    );
    assert!(matches!(
        Record::load(&mut k.state, &session).unwrap().turn,
        Turn::Idle {
            stop: Stop::Completed,
            ..
        }
    ));
    let before = effects(&k);
    assert_eq!(
        k.role_turn_begin("alice", "key", "p", "other").unwrap(),
        RoleBegin::Replay(Ok(answer.clone()))
    );
    assert_eq!(effects(&k), before);
    k.delete("alice", &session).unwrap();
    assert_eq!(
        k.role_turn_begin("alice", "key", "p", "other").unwrap(),
        RoleBegin::Replay(Ok(answer))
    );
}

#[test]
fn ac3_cancel_stores_interrupted_failure_once() {
    let mut k = kernel(r#"{"backend":"claude","tools":[],"ask":false}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    let failure = RoleFailure::Failed("cancelled: caller dropped role turn".into());
    assert_eq!(
        k.role_turn_finish("alice", "key", &session, turn, Err(failure.clone())),
        Err(failure.clone())
    );
    assert!(matches!(
        Record::load(&mut k.state, &session).unwrap().turn,
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
    assert_eq!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(failure.clone()))
    );
    assert_eq!(
        k.role_turn_finish("alice", "key", &session, turn, Ok("late".into())),
        Err(failure)
    );
}

#[test]
fn s424_14_provider_outage_keeps_unavailable_on_terminal_replay() {
    let mut k = kernel(r#"{"backend":"claude","tools":[],"ask":false}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "outage", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    let claim = k.drive_begin("alice", &session).unwrap();
    k.drive_end(
        "alice",
        &session,
        claim.turn,
        agent_kernel::DriveOutcome::Failed("provider-unavailable".into()),
    )
    .unwrap();
    let outage = RoleFailure::Unavailable("provider-unavailable".into());
    assert_eq!(
        k.role_turn_finish("alice", "outage", &session, turn, Err(outage.clone())),
        Err(outage.clone())
    );
    assert_eq!(
        k.role_turn_begin("alice", "outage", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(outage))
    );
}

#[test]
fn ac4_stopped_role_turn_settles_with_limit_cause() {
    let mut k = kernel(r#"{"backend":"claude","tools":[],"ask":false}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "limited", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    let claim = k.drive_begin("alice", &session).unwrap();
    k.drive_end(
        "alice",
        &session,
        claim.turn,
        DriveOutcome::Limit("turn-deadline".into()),
    )
    .unwrap();
    let stopped = RoleFailure::Failed("stopped: turn-deadline".into());
    assert_eq!(
        k.role_turn_begin("alice", "limited", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(stopped.clone()))
    );
    assert_eq!(
        k.role_turn_finish("alice", "limited", &session, turn, Err(stopped.clone())),
        Err(stopped)
    );
}

#[test]
fn ac3_drop_before_drive_charges_one_failed_replay_and_rejects_wrong_turn() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    let before = agent_kernel::quota::Usage::load(
        &mut k.state,
        &agent_kernel::quota::Usage::owner_key("alice"),
    )
    .bytes;
    let failure = RoleFailure::Failed("cancelled: caller dropped role turn".into());
    assert!(matches!(
        k.role_turn_finish("alice", "key", &session, turn + 1, Err(failure.clone())),
        Err(RoleFailure::Refused(_))
    ));
    assert_eq!(
        k.role_turn_finish("alice", "key", &session, turn, Err(failure.clone())),
        Err(failure.clone())
    );
    let charged = agent_kernel::quota::Usage::load(
        &mut k.state,
        &agent_kernel::quota::Usage::owner_key("alice"),
    )
    .bytes;
    assert!(charged > before);
    assert_eq!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(failure.clone()))
    );
    let replayed = agent_kernel::quota::Usage::load(
        &mut k.state,
        &agent_kernel::quota::Usage::owner_key("alice"),
    )
    .bytes;
    assert_eq!(replayed, charged);
    assert!(matches!(
        k.role_turn_finish("alice", "key", &session, turn + 1, Ok("overwrite".into())),
        Err(RoleFailure::Refused(_))
    ));
}

#[test]
fn ac1_tool_capabilities_and_missing_access_refuse_before_allocation() {
    for profile in [
        r#"{"backend":"claude","tools":["Read"]}"#,
        r#"{"backend":"claude","toolsets":["notes"]}"#,
        r#"{"backend":"claude","ask":true}"#,
        r#"{"backend":"openai","model":"gpt-5","delegates":["child"]}"#,
    ] {
        let mut k = kernel(profile);
        assert!(matches!(
            k.role_turn_begin("alice", "key", "p", "hello"),
            Err(RoleFailure::Refused(_))
        ));
        assert!(k.state.get("key/alice/key").is_none());
    }
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    assert!(matches!(
        k.role_turn_begin("bob", "key", "p", "hello"),
        Err(RoleFailure::NotAllowed(_))
    ));
}

#[test]
fn ac3_restart_reconciles_pending_without_new_effect() {
    let mut k = kernel(r#"{"backend":"claude","tools":[],"ask":false}"#);
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.host.generation = 2;
    let before = effects(&k);
    assert!(matches!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(RoleFailure::Failed(_)))
    ));
    assert_eq!(effects(&k), before);
    assert!(matches!(
        Record::load(&mut k.state, &session).unwrap().turn,
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
}

#[test]
fn review_f1_4_pending_key_reconciles_after_read_steps_old_session() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.host.generation = 2;
    k.read("alice", &session, 0, None, 10).unwrap();
    assert_eq!(Record::load(&mut k.state, &session).unwrap().boot, 2);
    assert!(matches!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(RoleFailure::Failed(cause))) if cause.starts_with("restart:")
    ));
    assert!(matches!(
        k.drive_begin("alice", &session),
        Err(KernelError::Busy(_))
    ));
}

#[test]
fn review_f1_4_pending_claim_reconciles_after_restart_timer() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    k.host.generation = 2;
    k.timer("restart");
    assert!(matches!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(RoleFailure::Failed(cause))) if cause.starts_with("restart:")
    ));
}

#[test]
fn review_f1_3_drive_capacity_differs_from_an_existing_claim() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.limits.provider = 0;
    assert_eq!(k.drive_begin("alice", &session).unwrap_err().code(), "busy");
    assert_eq!(
        k.role_drive_begin("alice", &session).unwrap_err().code(),
        "capacity"
    );
    k.limits.provider = 1;
    k.role_drive_begin("alice", &session).unwrap();
    assert_eq!(
        k.role_drive_begin("alice", &session).unwrap_err().code(),
        "busy"
    );
}

#[test]
fn review_f1_5_quota_refused_begin_commits_no_role_key_or_session() {
    let mut state = MemState::new();
    state
        .put("profile/p", br#"{"backend":"claude","tools":[]}"#.to_vec())
        .unwrap();
    crate::fixture_access::put(&mut state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut state)
    .unwrap();
    let before: Vec<_> = state
        .entries()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let (result, state, _) = call::run(
        state,
        FakeHost {
            generation: 1,
            now: 1000,
            ..FakeHost::default()
        },
        |k| {
            k.limits.account_bytes = 1;
            k.limits.reserve_bytes = 0;
            k.role_turn_begin_step("alice", "key", "p", "hello")
        },
    );
    assert!(matches!(result, Err(KernelError::Quota(_))), "{result:?}");
    let after: Vec<_> = state
        .entries()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(
        after, before,
        "a typed refusal cannot commit a pending role"
    );
}

#[test]
fn review_f1_5_quota_refused_finish_commits_no_partial_terminal_result() {
    let mut state = MemState::new();
    state
        .put("profile/p", br#"{"backend":"claude","tools":[]}"#.to_vec())
        .unwrap();
    crate::fixture_access::put(&mut state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut state)
    .unwrap();
    let host = FakeHost {
        generation: 1,
        now: 1000,
        ..FakeHost::default()
    };
    let (begin, state, host) = call::run(state, host, |k| {
        Ok(k.role_turn_begin("alice", "key", "p", "hello"))
    });
    let RoleBegin::Pending { session, turn, .. } = begin.unwrap().unwrap() else {
        panic!("not pending")
    };
    let before: Vec<_> = state
        .entries()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let (finish, state, _) = call::run(state, host, |k| {
        k.limits.account_bytes = 1;
        k.limits.reserve_bytes = 0;
        k.role_turn_finish_step(
            "alice",
            "key",
            &session,
            turn,
            Err(RoleFailure::Failed(format!(
                "cancelled: {}",
                "x".repeat(8192)
            ))),
        )
    });
    assert!(matches!(finish, Err(KernelError::Quota(_))), "{finish:?}");
    let after: Vec<_> = state
        .entries()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    assert_eq!(after, before, "failed finish cannot persist a partial Done");
}

#[test]
fn review_f1_6_claude_error_result_cannot_return_partial_answer() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    let mut adapter = ClaudeAdapter::new();
    for line in [
        json!({"type":"assistant","session_id":"s","message":{"id":"m1","type":"message","role":"assistant","model":"fake","content":[{"type":"text","text":"partial work"}],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":1,"output_tokens":1}}}),
        json!({"type":"result","subtype":"error_during_execution","is_error":true,"duration_ms":1,"duration_api_ms":1,"num_turns":1,"result":"","session_id":"s","total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}),
        json!({"type":"system","subtype":"session_state_changed","state":"idle"}),
    ] {
        for out in adapter.line(line.to_string().as_bytes(), 1000) {
            k.drive_claude_event("alice", &session, turn, ProviderEvent::Out(out))
                .unwrap();
        }
    }
    let text = k.role_turn_final_text("alice", &session, turn);
    assert!(matches!(
        k.role_turn_finish("alice", "key", &session, turn, text),
        Err(RoleFailure::Failed(_))
    ));
}

#[test]
fn review_f1_7_provider_end_keeps_its_consent_cause_on_the_turn() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    k.drive_end(
        "alice",
        &session,
        turn,
        DriveOutcome::ProviderEnded {
            cause: Some("consent-refused".into()),
        },
    )
    .unwrap();
    let rec = Record::load(&mut k.state, &session).unwrap();
    assert!(matches!(
        rec.turn,
        Turn::Idle {
            stop: Stop::Failed { error, cause: Some(cause) },
            ..
        } if error == "provider-ended" && cause == "consent-refused"
    ));
}

#[test]
fn ac2_conflicting_key_and_changed_pin_refuse_before_allocation() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    k.start("alice", "key", "p", "{}", "hello").unwrap();
    assert!(matches!(
        k.role_turn_begin("alice", "key", "p", "hello"),
        Err(RoleFailure::Refused(_))
    ));
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    k.state
        .put(
            "profile/p",
            br#"{"backend":"claude","tools":[],"max-turns":2}"#.to_vec(),
        )
        .unwrap();
    assert!(matches!(
        k.role_turn_begin("alice", "key", "p", "hello"),
        Err(RoleFailure::Refused(_))
    ));
}

#[test]
fn ac3_unreadable_final_text_is_typed_and_replayed() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    let failure = RoleFailure::Unreadable("no final agent text".into());
    assert_eq!(
        k.role_turn_finish("alice", "key", &session, turn, Ok("  ".into())),
        Err(failure.clone())
    );
    assert_eq!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(failure))
    );
}

#[test]
fn ac3_late_success_cannot_replace_interrupted_turn() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    k.drive_end("alice", &session, turn, DriveOutcome::Interrupted)
        .unwrap();
    assert!(matches!(
        k.role_turn_finish("alice", "key", &session, turn, Ok("late".into())),
        Err(RoleFailure::Failed(_))
    ));
    assert!(matches!(
        k.role_turn_begin("alice", "key", "p", "hello").unwrap(),
        RoleBegin::Replay(Err(RoleFailure::Failed(_)))
    ));
}

#[test]
fn ac1_extracts_only_final_assistant_text() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let RoleBegin::Pending { session, turn, .. } =
        k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    k.drive_begin("alice", &session).unwrap();
    let message = agent_kernel::adapters::Out {
        entry: Some(agent_kernel::adapters::Entry {
            kind: agent_kernel::adapters::Kind::Message,
            uuid: None,
            body: serde_json::json!({"role":"assistant","content":[{"type":"text","text":"final"}]}),
        }),
        ..Default::default()
    };
    k.drive_claude_event("alice", &session, turn, ProviderEvent::Out(message))
        .unwrap();
    k.drive_claude_event(
        "alice",
        &session,
        turn,
        ProviderEvent::Turn(Turn::Idle {
            stop: Stop::Completed,
            seconds: None,
            tools: None,
            tokens: None,
        }),
    )
    .unwrap();
    assert_eq!(
        k.role_turn_final_text("alice", &session, turn).unwrap(),
        "final"
    );
}

#[test]
fn ac1_openai_final_output_text_is_extracted() {
    let mut k = kernel(r#"{"backend":"openai","model":"gpt-5","tools":[]}"#);
    let RoleBegin::Pending {
        session,
        turn,
        backend,
    } = k.role_turn_begin("alice", "key", "p", "hello").unwrap()
    else {
        panic!("not pending")
    };
    assert_eq!(backend, Backend::Openai);
    k.drive_begin("alice", &session).unwrap();
    k.drive_openai_head("alice", &session, turn, 200, "text/event-stream")
        .unwrap();
    let item = serde_json::json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"openai final"}]});
    let done = serde_json::json!({"type":"response.output_item.done","output_index":0,"item":item});
    k.drive_openai_event("alice", &session, turn, done.to_string().as_bytes())
        .unwrap();
    let event = serde_json::json!({"type":"response.completed","response":{"id":"r","usage":{"input_tokens":2,"output_tokens":3},"output":[item]}});
    k.drive_openai_event("alice", &session, turn, event.to_string().as_bytes())
        .unwrap();
    assert_eq!(
        k.role_turn_final_text("alice", &session, turn).unwrap(),
        "openai final"
    );
}

#[test]
fn ac3_five_failure_variants_remain_distinct_on_durable_wire() {
    let failures = [
        RoleFailure::NotAllowed("access".into()),
        RoleFailure::Refused("profile".into()),
        RoleFailure::Unavailable("account".into()),
        RoleFailure::Failed("model".into()),
        RoleFailure::Unreadable("text".into()),
    ];
    let encoded: Vec<_> = failures
        .iter()
        .map(|f| serde_json::to_string(f).unwrap())
        .collect();
    assert_eq!(
        encoded.len(),
        encoded
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    );
    for (failure, wire) in failures.iter().zip(encoded) {
        assert_eq!(
            &serde_json::from_str::<RoleFailure>(&wire).unwrap(),
            failure
        );
    }
}

#[test]
fn ac3_capacity_unavailable_is_distinct_from_profile_refusal() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    k.limits.owner_sessions = 0;
    assert!(matches!(
        k.role_turn_begin("alice", "key", "p", "hello"),
        Err(RoleFailure::Unavailable(_))
    ));
}

#[test]
fn ac1_agt_f_58_owner_session_cap_only_names_session_limit() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    k.limits.owner_sessions = 1;
    let RoleBegin::Pending { session, .. } =
        k.role_turn_begin("alice", "first", "p", "hello").unwrap()
    else {
        panic!("first role did not start")
    };
    assert!(
        matches!(k.role_turn_begin("alice", "second", "p", "hello"), Err(RoleFailure::Unavailable(cause)) if cause.starts_with("session-limit: 1 stored sessions per owner") && cause.contains("delete"))
    );
    k.delete("alice", &session).unwrap();
    assert!(matches!(
        k.role_turn_begin("alice", "second", "p", "hello"),
        Ok(RoleBegin::Pending { .. })
    ));
}

#[test]
fn ac1_agt_f_58_deleted_role_sessions_reuse_owner_slot_and_key() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    k.limits.owner_sessions = 64;
    for n in 0..65 {
        let key = format!("role-{n}");
        let RoleBegin::Pending { session, turn, .. } =
            k.role_turn_begin("alice", &key, "p", "hello").unwrap()
        else {
            panic!("role did not start")
        };
        k.drive_begin("alice", &session).unwrap();
        let answer = k
            .role_turn_finish("alice", &key, &session, turn, Ok("ready".into()))
            .unwrap();
        assert!(matches!(
            k.delete("bob", &session),
            Err(KernelError::NotOwner)
        )); // AGT-F-7
        k.delete("alice", &session).unwrap();
        assert_eq!(
            k.role_turn_begin("alice", &key, "p", "hello").unwrap(),
            RoleBegin::Replay(Ok(answer))
        );
    }
}

#[test]
fn ac2_agt_f_58_kept_finished_role_sessions_fill_owner_cap() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    for n in 0..64 {
        let key = format!("role-{n}");
        let RoleBegin::Pending { session, turn, .. } =
            k.role_turn_begin("alice", &key, "p", "hello").unwrap()
        else {
            panic!("role did not start")
        };
        k.drive_begin("alice", &session).unwrap();
        k.role_turn_finish("alice", &key, &session, turn, Ok("ready".into()))
            .unwrap();
    }
    assert!(
        matches!(k.role_turn_begin("alice", "role-64", "p", "hello"),
        Err(RoleFailure::Unavailable(cause)) if cause == "session-limit: 64 stored sessions per owner; delete a session to free a slot")
    );
}

#[test]
fn s569_ac1_interrupted_role_key_replays_with_replacement() {
    for profile in [
        r#"{"backend":"claude","tools":[]}"#,
        r#"{"backend":"openai","model":"gpt-5","tools":[]}"#,
    ] {
        for replacement in [None, Some("replacement")] {
            let mut k = kernel(profile);
            let RoleBegin::Pending { session, turn, .. } = k
                .role_turn_begin("alice", "role", "p", "role prompt")
                .unwrap()
            else {
                panic!("not pending")
            };
            assert_eq!(k.drive_begin("alice", &session).unwrap().turn, turn);
            k.interrupt("alice", &session, replacement).unwrap();
            let interrupted = RoleBegin::Replay(Err(RoleFailure::Failed("interrupted".into())));
            assert_eq!(
                k.role_turn_begin("alice", "role", "p", "role prompt")
                    .unwrap(),
                interrupted
            ); // AGT-F-6 AGT-F-11
            if replacement.is_some() {
                let next = k.drive_begin("alice", &session).unwrap().turn;
                assert_eq!(next, turn + 1);
                k.drive_end("alice", &session, next, DriveOutcome::Completed)
                    .unwrap();
                assert_eq!(
                    k.role_turn_begin("alice", "role", "p", "role prompt")
                        .unwrap(),
                    interrupted
                ); // AGT-F-6 replacement cannot settle the role key
            }
        }
    }
}

#[test]
fn s569_ac3_cancel_before_drive_keeps_role_pending() {
    let mut k = kernel(r#"{"backend":"claude","tools":[]}"#);
    let first = k
        .role_turn_begin("alice", "role", "p", "role prompt")
        .unwrap();
    let RoleBegin::Pending { ref session, .. } = first else {
        panic!("not pending")
    };
    k.cancel("alice", session).unwrap();
    assert!(matches!(
        k.role_turn_begin("alice", "role", "p", "role prompt")
            .unwrap(),
        RoleBegin::Pending { .. }
    )); // AGT-F-6
}
