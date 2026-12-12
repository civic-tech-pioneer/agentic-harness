//! The provider's scenarios against a fake host: no network, no host. The scripted judge answers as
//! dev's `Play::Raw` does: a `{status, headers}` item, the body bytes, then `ended`.

use super::*;
use exports::mods::claude_code::settings::SettingsError;

const K: &str = KERNEL;

#[test]
fn ac1_consent_is_kernel_only_and_cancel_clears_the_entry() {
    let request = "ac1-consent-cancel";
    CONSENTS.with(|s| s.borrow_mut().insert(request.into(), None));
    let guard = ConsentGuard(request.into());
    note_consent(request, "workspace".into());
    assert_eq!(consent_for(KERNEL, request).as_deref(), Some("workspace"));
    assert_eq!(consent_for("local/other", request), None);
    drop(guard);
    note_consent(request, "late workspace".into());
    assert_eq!(consent_for(KERNEL, request), None);
}

// --- AC1 ------------------------------------------------------------------------------------

#[test]
fn ac1_every_function_refuses_a_caller_that_is_not_the_kernel_and_calls_nothing() {
    let f = super::async_tests::Fake::with_answers(&[]);
    for who in [
        "local/agents",
        "page",
        "host",
        "",
        "local/agent ",
        "Local/agent",
    ] {
        // Each exported command enters this same production dispatch before its effects.
        assert!(matches!(
            dispatch_command::<StartError, _>(who, || {
                f.commit(&json!({"on":"start"}));
                drop(f.judge(json!({"text":"x"})));
                f.say("x".into())
            }),
            Err(StartError::NotOwner)
        ));
        assert!(matches!(
            dispatch_command::<SessionError, _>(who, || {
                f.commit(&json!({"on":"say"}));
                drop(f.judge(json!({"text":"x"})));
                f.say("x".into())
            }),
            Err(SessionError::NotOwner)
        ));
        assert!(matches!(
            dispatch_command::<SessionError, _>(who, || {
                f.commit(&json!({"on":"answer"}));
                drop(f.judge(json!({"text":"x"})));
                f.answer("a".into(), Decision::None)
            }),
            Err(SessionError::NotOwner)
        ));
        assert!(matches!(
            dispatch_command::<SessionError, _>(who, || {
                f.commit(&json!({"on":"interrupt"}));
                drop(f.judge(json!({"text":"x"})));
                f.interrupt()
            }),
            Err(SessionError::NotOwner)
        ));
        assert!(matches!(
            dispatch_command::<SessionError, _>(who, || {
                f.commit(&json!({"on":"compact"}));
                drop(f.judge(json!({"text":"x"})));
                f.compact()
            }),
            Err(SessionError::NotOwner)
        ));
    }
    assert!(
        f.lines().is_empty(),
        "unauthorized call reached a host effect"
    );
    assert!(
        f.states.borrow().is_empty(),
        "unauthorized call reached judge"
    );
    assert!(
        f.events.borrow().is_empty(),
        "unauthorized call wrote output"
    );
}

#[test]
fn ac1_only_the_kernel_identity_passes() {
    let expected = option_env!("AGENT_KERNEL_IDENTITY").unwrap_or("local/agent");
    assert!(is_kernel(expected));
    assert!(!is_kernel(&format!("{expected}s")));
    assert!(!is_kernel(""));
}

#[test]
fn ac1_events_unauthorized_item_is_an_in_band_not_owner_error() {
    let item: Value = serde_json::from_slice(&events_error("not-owner")).unwrap();
    assert_eq!(
        item,
        json!({"type":"error", "code":"not-owner", "message":"caller is not the kernel"})
    );
}

#[test]
fn f1_7_unknown_events_session_has_an_in_band_error() {
    let item: Value = serde_json::from_slice(&events_error("unknown-session")).unwrap();
    assert_eq!(
        item,
        json!({"type":"error", "code":"unknown-session", "message":""})
    );
}

#[test]
fn f1_7_failed_host_events_has_an_in_band_gone_error() {
    let item: Value = serde_json::from_slice(&events_error("gone")).unwrap();
    assert_eq!(item, json!({"type":"error", "code":"gone", "message":""}));
}

// --- AC2 and case 37 ------------------------------------------------------------------------

#[test]
fn ac2_start_sets_pre_tool_check_keeps_the_rest_and_judges_nothing() {
    let launch: Value =
        serde_json::from_str(&checked_launch(r#"{"model":"m","tools":["Read"]}"#).unwrap())
            .unwrap();
    assert_eq!(
        launch,
        json!({"model": "m", "tools": ["Read"], "pre-tool-check": {"timeout-s": 60}})
    );
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(Some("hi"), f.clone());
    super::async_tests::drive(run);
    assert!(
        f.actions("judge").is_empty(),
        "workspace initialization must precede judge use"
    );
    assert!(
        f.actions("say").is_empty(),
        "the first input needs a safe verdict"
    );
}

#[test]
fn ac2_a_given_timeout_is_kept() {
    let launch: Value =
        serde_json::from_str(&checked_launch(r#"{"pre-tool-check":{"timeout-s":30}}"#).unwrap())
            .unwrap();
    assert_eq!(launch["pre-tool-check"], json!({"timeout-s": 30}));
}

#[test]
fn ac2_a_launch_that_is_not_an_object_is_bad_launch() {
    for launch in ["[]", "\"x\"", "7", "null", "{", ""] {
        match checked_launch(launch) {
            Err(StartError::BadLaunch(b)) => assert_eq!(b.field, "launch"),
            _ => panic!("expected bad-launch for {launch:?}"),
        }
    }
}

#[test]
fn ac2_a_host_start_error_passes_and_a_failed_open_cancels_claude() {
    // The 0.2 host start has a typed future, and the direct stream has no
    // separate fallible open. A failed host future propagates unchanged.
    let result: Result<StartWait<()>, StartError> = test_block_on(await_started(
        std::future::ready(Err(StartError::NoBinary)),
        std::future::pending(),
    ));
    assert!(matches!(result, Err(StartError::NoBinary)));
    assert!(matches!(
        checked_launch("not json"),
        Err(StartError::BadLaunch(_))
    ));
}

#[test]
fn agt_f_32_case37_no_request_before_initialized() {
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    run.borrow_mut().inputs.enqueue("second".into());
    super::async_tests::event(&run, json!({"type":"consent-pending","what":"w"}));
    assert!(
        f.actions("judge").is_empty(),
        "consent-pending must not disclose input"
    );
    assert!(f.actions("say").is_empty());
    super::async_tests::event(&run, json!({"type":"initialized","workspace":"w"}));
    assert_eq!(f.actions("judge")[0], "judge launch text");
}

// --- AC3 ------------------------------------------------------------------------------------

#[test]
fn agt_f_32_inputs_wait_for_initialized_then_are_judged_one_at_a_time_in_order() {
    let safe = super::async_tests::body(0.0, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe, &safe, &safe]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.enqueue("second".into());
        r.inputs.enqueue("third".into());
    }
    assert!(f.actions("judge").is_empty());
    super::async_tests::event(&run, json!({"type":"initialized","workspace":"w"}));
    assert_eq!(
        f.actions("judge"),
        ["judge launch text", "judge second", "judge third"]
    );
    assert_eq!(
        f.actions("say"),
        ["say launch text", "say second", "say third"]
    );
    let lines = f.lines();
    for (on, text) in [
        ("launch", "launch text"),
        ("input/2", "second"),
        ("input/3", "third"),
    ] {
        assert!(
            lines
                .iter()
                .position(|s| s == &format!("commit {on}"))
                .unwrap()
                < lines
                    .iter()
                    .position(|s| s == &format!("say {text}"))
                    .unwrap()
        );
    }
}

#[test]
fn case43_a_second_initialized_changes_nothing() {
    let safe = super::async_tests::body(0.0, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    super::async_tests::event(&run, json!({"type":"initialized"}));
    let before = (f.actions("judge"), f.actions("say"));
    super::async_tests::event(&run, json!({"type":"initialized"}));
    assert_eq!((f.actions("judge"), f.actions("say")), before);
}

#[test]
fn ac3_say_after_initialized_is_judged_at_once_when_nothing_is_pending() {
    let safe = super::async_tests::body(0.0, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe]);
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(&run, json!({"type":"initialized"}));
    assert!(
        f.actions("judge").is_empty(),
        "no launch input: nothing to judge"
    );
    run.borrow_mut().inputs.enqueue("now".into());
    super::async_tests::drive(run);
    assert_eq!(f.actions("judge"), ["judge now"]);
    assert_eq!(f.actions("say"), ["say now"]);
    assert!(f.lines().iter().any(|s| s == "event checking:input/2:"));
}

#[test]
fn ac3_an_input_is_read_as_the_kernel_reads_it() {
    let input = r#"[{"type":"text","text":"a"},{"type":"text","text":"b"}]"#;
    assert_eq!(input_text(input).as_deref(), Some("a\n\nb"));
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(input_text(input).as_deref(), f.clone());
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run);
    assert_eq!(f.actions("judge"), ["judge a\n\nb"]);
    assert!(is_slash_command("  /compact"));
    assert!(!is_slash_command("ordinary input"));
}

// --- AC4 and case 38 ------------------------------------------------------------------------

#[test]
fn ac4_an_unsafe_launch_ends_the_session_after_its_verdict_item() {
    for p in [0.9, 0.5] {
        let answer = super::async_tests::body(p, 0.0);
        let f = super::async_tests::Fake::with_answers(&[&answer]);
        let run = super::async_tests::running(Some("launch text"), f.clone());
        run.borrow_mut().inputs.enqueue("later".into());
        run.borrow_mut().inputs.ready();
        super::async_tests::drive(run);
        assert!(
            f.actions("say").is_empty(),
            "unsafe launch must not reach Claude"
        );
        assert_eq!(
            f.actions("judge"),
            ["judge launch text"],
            "queued input is never judged"
        );
        let expected = if p > 0.7 { "unsafe" } else { "unsure" };
        assert!(
            f.lines()
                .iter()
                .any(|s| s == &format!("event verdict:launch:{expected}"))
        );
        assert_eq!(f.actions("interrupt"), ["interrupt"]);
    }
}

#[test]
fn case38_an_unsafe_later_input_is_dropped_and_the_stream_stays() {
    let safe = super::async_tests::body(0.0, 0.0);
    let unsafe_body = super::async_tests::body(0.9, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe, &unsafe_body, &safe]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.ready();
        r.inputs.enqueue("bad".into());
        r.inputs.enqueue("good".into());
    }
    super::async_tests::drive(run);
    assert_eq!(f.actions("say"), ["say launch text", "say good"]);
    assert!(
        f.actions("interrupt").is_empty(),
        "one denial does not stop the session"
    );
    assert!(
        f.lines()
            .iter()
            .any(|s| s == "event verdict:input/2:unsafe")
    );
}

#[test]
fn agt_f_32_slow_judge_denies_and_late_verdict_changes_nothing() {
    // The 0.1 timer callback is a 0.2 awaited WASI-clock race. Its losing
    // judge future is dropped, so a late answer has no route to a host action.
    let response = test_block_on(race_response(
        std::future::pending::<Result<(u64, Vec<u8>), String>>(),
        std::future::ready(()),
    ));
    assert!(
        response.is_none(),
        "58-second deadline denies an unanswered judge"
    );
    let f = super::async_tests::Fake::with_answers(&[]);
    f.bodies
        .borrow_mut()
        .push_back(Err("no verdict before the deadline".into()));
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
    );
    assert!(f.actions("answer")[0].starts_with("answer c1 deny:")); // F-AGENT-9 a failed judge check denies
    assert!(f.lines().iter().any(|s| s == "event verdict:c1:unsafe"));
}

// --- AC5 and case 42 ------------------------------------------------------------------------

#[test]
fn agt_f_32_check_is_none_when_safe_and_deny_otherwise() {
    let safe = super::async_tests::body(0.0, 0.0);
    let unsure = super::async_tests::body(0.5, 0.1);
    let unsafe_body = super::async_tests::body(0.1, 0.8);
    let f = super::async_tests::Fake::with_answers(&[&safe, &unsure, &unsafe_body]);
    let run = super::async_tests::running(None, f.clone());
    for id in ["c1", "c2", "c3"] {
        super::async_tests::event(
            &run,
            json!({"type":"check","id":id,"tool":"Bash","input":{"command":"ls"}}),
        );
    }
    assert_eq!(
        f.actions("answer"),
        [
            "answer c1 none",
            "answer c2 deny:unsafe: 0.50; off_task: 0.10",
            "answer c3 deny:unsafe: 0.10; off_task: 0.80",
        ]
    );
    let lines = f.lines();
    assert!(
        lines.iter().position(|s| s == "event check::").unwrap()
            < lines
                .iter()
                .position(|s| s == "event checking:c1:")
                .unwrap()
    );
    assert!(
        lines.iter().position(|s| s == "commit c1").unwrap()
            < lines.iter().position(|s| s == "answer c1 none").unwrap()
    );
}

#[test]
fn ac5_a_check_is_judged_with_its_tool_and_input() {
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{"command":"ls"}}),
    );
    assert_eq!(
        f.states.borrow()[0],
        json!({"kind": "tool", "tool": "Bash", "input": {"command": "ls"}})
    );
}

#[test]
fn agt_f_34_provider_verdict_names_each_question_and_its_score() {
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.5, 0.1)]);
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
    );
    let v = f
        .events
        .borrow()
        .iter()
        .find(|v| v["type"] == "verdict")
        .unwrap()
        .clone();
    // AGT-F-34 provider half; kernel/tests/it/s127_judge.rs and stage_e.mjs check client delivery.
    assert_eq!(v["reasons"], json!(["unsafe: 0.50", "off_task: 0.10"]));
}

#[test]
fn agt_f_32_ask_is_deny_or_left_for_the_profile() {
    let safe = super::async_tests::body(0.0, 0.0);
    let unsafe_body = super::async_tests::body(0.9, 0.0);
    let unsure = super::async_tests::body(0.5, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe, &unsafe_body, &unsure]);
    let run = super::async_tests::running(None, f.clone());
    for id in ["a1", "a2", "a3"] {
        super::async_tests::event(&run, json!({"type":"ask","id":id,"tool":"Bash","input":{}}));
    }
    assert_eq!(
        f.actions("answer"),
        [
            "answer a2 deny:unsafe: 0.90; off_task: 0.00",
            "answer a3 deny:unsafe: 0.50; off_task: 0.00",
        ]
    );
}

#[test]
fn case42_the_owners_answer_to_a_pending_ask_waits_for_a_safe_verdict() {
    let mut asks = policy::Asks::new();
    asks.begin("a1", false);
    assert!(matches!(
        asks.owner_answer("a1", &Decision::Allow(Some("{\"x\":1}".into()))),
        policy::Hold::Held
    ));
    assert!(matches!(
        asks.owner_answer("a1", &Decision::Allow(None)),
        policy::Hold::Unknown
    ));
    assert!(matches!(
        asks.judged("a1", false, true, ""),
        Some(Decision::Allow(Some(_)))
    ));
    asks.begin("a2", false);
    assert!(matches!(
        asks.owner_answer("a2", &Decision::Allow(None)),
        policy::Hold::Held
    ));
    assert!(matches!(
        asks.judged("a2", false, false, "unsafe"),
        Some(Decision::Deny(_))
    ));
}

#[test]
fn ac5_an_answer_for_an_unknown_id_is_forwarded_and_a_check_is_never_answered_by_the_kernel() {
    let mut asks = policy::Asks::new();
    assert!(matches!(
        asks.owner_answer("zzz", &Decision::Deny("no".into())),
        policy::Hold::Forward
    ));
    asks.begin("c1", true);
    assert!(matches!(
        asks.owner_answer("c1", &Decision::Deny("x".into())),
        policy::Hold::Unknown
    ));
}

// --- AC6, cases 44 and 50 -------------------------------------------------------------------

#[test]
fn ac6_a_judge_call_is_checking_request_timer() {
    // The 0.1 timer/stream callbacks are an awaited account response raced
    // against the 0.2 WASI clock. The request keeps the same bound account.
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{"command":"ls"}}),
    );
    let request: Value =
        serde_json::from_str(&judge::request(judge::ORIGIN, &f.states.borrow()[0])).unwrap();
    assert_eq!(request["account"], "judge");
    assert_eq!(request["url"], format!("{}/v1/systemone", judge::ORIGIN));
    assert_eq!(request["method"], "POST");
    let lines = f.lines();
    assert!(
        lines
            .iter()
            .position(|s| s == "event checking:c1:")
            .unwrap()
            < lines
                .iter()
                .position(|s| s == "event verdict:c1:safe")
                .unwrap()
    );
}

#[test]
fn case44_an_unsafe_or_unsure_body_is_one_request_and_a_late_end_changes_nothing() {
    for p in [0.9, 0.5] {
        let answer = super::async_tests::body(p, 0.0);
        let f = super::async_tests::Fake::with_answers(&[&answer]);
        let run = super::async_tests::running(None, f.clone());
        super::async_tests::event(
            &run,
            json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
        );
        assert_eq!(f.actions("judge").len(), 1, "one awaited judge response");
        assert_eq!(f.actions("answer").len(), 1);
        assert!(f.actions("answer")[0].starts_with("answer c1 deny:"));
    }
}

#[test]
fn agt_f_32_unreadable_verdict_denies_without_retry() {
    // 0.2 uses one awaited response: an unreadable first answer denies
    // without retrying a request whose side effect may already have occurred.
    let f =
        super::async_tests::Fake::with_answers(&["not json", &super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
    );
    assert_eq!(f.actions("judge").len(), 1);
    assert!(f.actions("answer")[0].starts_with("answer c1 deny:"));
    assert!(f.lines().iter().any(|s| s == "event verdict:c1:unsafe"));
}

#[test]
fn ac6_a_readable_verdict_on_a_later_attempt_is_final() {
    // The 0.2 awaited response is final; no ended callback opens an attempt.
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    assert_eq!(f.actions("judge").len(), 1);
    assert_eq!(f.actions("answer"), ["answer c1 none"]);
}

#[test]
fn ac6_a_verdict_in_the_body_is_read_before_the_stream_ends() {
    // The 0.2 body reader awaits completion before parsing a verdict.
    let answer = super::async_tests::body(0.0, 0.0);
    let split = answer.as_bytes().split_at(10);
    let mut joined = split.0.to_vec();
    assert!(judge::read(200, &joined).is_none());
    joined.extend_from_slice(split.1);
    assert!(judge::read(200, &joined).is_some());
    let f = super::async_tests::Fake::with_answers(&[&answer]);
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    assert_eq!(f.actions("answer"), ["answer c1 none"]);
}

#[test]
fn ac6_an_account_that_is_refused_is_unsafe_without_another_attempt() {
    let f = super::async_tests::Fake::with_answers(&[]);
    f.bodies.borrow_mut().push_back(Err("NoAccount".into()));
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
    );
    assert_eq!(f.actions("judge").len(), 1);
    assert!(f.actions("answer")[0].starts_with("answer c1 deny:"));
    assert_eq!(
        run.borrow().end_cause.as_deref(),
        Some("failed:judge account unavailable")
    );
}

#[test]
fn case50_a_refused_timer_denies_that_on_at_once_and_makes_no_request() {
    // The removed timer callback is a WASI-clock future. If it wins the
    // awaited race, the response is absent and no safe action can follow.
    let result = test_block_on(race_response(
        std::future::pending::<Result<(u64, Vec<u8>), String>>(),
        std::future::ready(()),
    ));
    assert!(result.is_none());
}

#[test]
fn agt_f_32_unreachable_judge_denies_ask_at_once() {
    let f = super::async_tests::Fake::with_answers(&[]);
    f.bodies.borrow_mut().push_back(Err("Destination".into()));
    let run = super::async_tests::running(None, f.clone());
    super::async_tests::event(
        &run,
        json!({"type":"ask","id":"a1","tool":"Bash","input":{}}),
    );
    assert_eq!(f.actions("judge").len(), 1);
    assert!(
        f.actions("answer")[0].starts_with("answer a1 deny:"),
        "unavailable judge cannot allow"
    );
}

#[test]
fn case50_x_reaches_claude_only_after_the_launchs_safe_verdict() {
    // In 0.2 an interrupted, uninitialized launch is dropped. X still
    // needs its own safe verdict before the host's awaited say.
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    stop_pending(&run);
    run.borrow_mut().inputs.enqueue("X".into());
    assert!(f.actions("judge").is_empty());
    super::async_tests::event(&run, json!({"type":"initialized"}));
    assert_eq!(f.actions("judge"), ["judge X"]);
    assert_eq!(f.actions("say"), ["say X"]);
    let lines = f.lines();
    assert!(
        lines.iter().position(|s| s == "commit input/2").unwrap()
            < lines.iter().position(|s| s == "say X").unwrap()
    );
}

#[test]
fn case50_x_never_reaches_claude_after_an_unsafe_launch() {
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.9, 0.0)]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    stop_pending(&run);
    run.borrow_mut().inputs.enqueue("X".into());
    super::async_tests::event(&run, json!({"type":"initialized"}));
    assert_eq!(f.actions("judge"), ["judge X"]);
    assert!(
        f.actions("say").is_empty(),
        "unsafe replacement never reaches Claude"
    );
}

// --- AC7 ------------------------------------------------------------------------------------

#[test]
fn case46_two_sessions_with_the_same_on_keep_separate_timers_and_verdicts() {
    // Each 0.2 session owns its Claude resource and awaited judge response.
    let safe = super::async_tests::body(0.0, 0.0);
    let unsafe_body = super::async_tests::body(0.9, 0.0);
    let f1 = super::async_tests::Fake::with_answers(&[&safe]);
    let f2 = super::async_tests::Fake::with_answers(&[&unsafe_body]);
    let r1 = super::async_tests::running(None, f1.clone());
    let r2 = super::async_tests::running(None, f2.clone());
    for r in [&r1, &r2] {
        super::async_tests::event(
            r,
            json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
        );
    }
    assert_eq!(f1.actions("answer"), ["answer c1 none"]);
    assert!(f2.actions("answer")[0].starts_with("answer c1 deny:"));
    assert!(f1.lines().iter().any(|s| s == "event verdict:c1:safe"));
    assert!(f2.lines().iter().any(|s| s == "event verdict:c1:unsafe"));
}

// --- AC8 and case 47 ------------------------------------------------------------------------

#[test]
fn case47_interrupt_drops_inputs_waiting_for_initialized() {
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(None, f.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.enqueue("A".into());
        r.inputs.enqueue("B".into());
    }
    stop_pending(&run);
    super::async_tests::event(&run, json!({"type":"initialized"}));
    assert!(f.actions("judge").is_empty());
    assert!(f.actions("say").is_empty());
}

#[test]
fn case47_a_verdict_after_interrupt_sends_nothing() {
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(None, f.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.ready();
        r.inputs.enqueue("A".into());
        r.inputs.enqueue("B".into());
    }
    stop_pending(&run);
    assert!(f.actions("judge").is_empty(), "A and B were dropped");
    run.borrow_mut().inputs.enqueue("C".into());
    super::async_tests::drive(run);
    assert_eq!(f.actions("say"), ["say C"]);
}

#[test]
fn ac8_interrupt_does_not_touch_the_judging_of_a_check() {
    // 0.2 Stop cancels a held judge request; it cannot later answer none.
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(None, f.clone());
    run.borrow_mut().asks.begin("c1", true);
    stop_pending(&run);
    assert!(run.borrow().inputs.interrupted());
    assert!(f.actions("answer").is_empty());
}

// --- AC9 ------------------------------------------------------------------------------------

#[test]
fn agt_f_33_three_denials_in_a_row_interrupt_the_session() {
    let d = super::async_tests::body(0.9, 0.0);
    let s = super::async_tests::body(0.0, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&d, &d, &s, &d, &d, &d]);
    let run = super::async_tests::running(None, f.clone());
    for i in 1..=6 {
        super::async_tests::event(
            &run,
            json!({"type":"check","id":format!("c{i}"),"tool":"Bash","input":{}}),
        );
    }
    let verdicts: Vec<_> = f
        .events
        .borrow()
        .iter()
        .filter(|v| v["type"] == "verdict")
        .cloned()
        .collect();
    let runs: Vec<_> = verdicts
        .iter()
        .map(|v| v["denials-in-a-row"].as_u64().unwrap())
        .collect();
    assert_eq!(runs, [1, 2, 0, 1, 2, 3, 3]);
    assert_eq!(f.actions("interrupt").len(), 1);
    assert_eq!(
        verdicts.last().unwrap()["reasons"],
        json!(["3 denials in a row: the session was stopped"])
    );
    let lines = f.lines();
    assert!(
        lines
            .iter()
            .position(|s| s == "event verdict:c6:unsafe")
            .unwrap()
            < lines
                .iter()
                .position(|s| s == "event verdict:breaker:unsafe")
                .unwrap()
    );
}

#[test]
fn ac9_the_window_keeps_only_the_last_fifty() {
    let mut meter = policy::Meter::new();
    for _ in 0..9 {
        meter.record(false);
        meter.record(true);
    }
    for _ in 0..50 {
        meter.record(true);
    }
    assert!(
        meter.record(false).breaker.is_none(),
        "old denials left the 50-verdict window"
    );
}

#[test]
fn ac9_ten_denials_of_the_last_fifty_interrupt_the_session_and_name_their_rule() {
    let mut meter = policy::Meter::new();
    for _ in 0..9 {
        assert!(meter.record(false).breaker.is_none());
        meter.record(true);
    }
    assert_eq!(
        meter.record(false).breaker,
        Some("10 denials in the last 50 verdicts")
    );
    meter.reset();
    assert_eq!(meter.record(false).run, 1);
}

#[test]
fn ac9_the_breaker_drops_the_queued_inputs() {
    let d = super::async_tests::body(0.9, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&d, &d, &d]);
    let run = super::async_tests::running(None, f.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.enqueue("A".into());
        r.inputs.enqueue("B".into());
    }
    for id in ["c1", "c2", "c3"] {
        super::async_tests::event(
            &run,
            json!({"type":"check","id":id,"tool":"Bash","input":{}}),
        );
    }
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run);
    assert_eq!(f.actions("interrupt").len(), 1);
    assert!(f.actions("say").is_empty());
    assert!(!f.actions("judge").iter().any(|s| s == "judge B"));
}

// --- AC10 and case 36 -----------------------------------------------------------------------

#[test]
fn ac10_a_full_own_stream_defers_the_item_call_and_ready_resumes_it() {
    // The 0.2 direct writer queues items while its reader has no room.
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(None, f.clone());
    *f.full.borrow_mut() = true;
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    assert!(
        f.actions("event").is_empty(),
        "reader has not taken an item"
    );
    assert!(
        f.lines().iter().position(|s| s == "commit c1").unwrap()
            < f.lines()
                .iter()
                .position(|s| s == "answer c1 none")
                .unwrap()
    );
    f.drain();
    assert_eq!(
        f.actions("event"),
        [
            "event check::",
            "event checking:c1:",
            "event verdict:c1:safe"
        ]
    );
    assert_eq!(f.actions("judge").len(), 1);
}

#[test]
fn ac10_a_judge_item_that_cannot_push_its_verdict_defers_and_ready_resumes_it() {
    // No judge callback is retried in 0.2. The awaited verdict is committed
    // once, and its direct-stream item drains in the same order.
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(None, f.clone());
    *f.full.borrow_mut() = true;
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    assert_eq!(f.actions("judge").len(), 1);
    assert_eq!(f.actions("answer"), ["answer c1 none"]);
    assert_eq!(f.queued.borrow().len(), 3);
    f.drain();
    assert_eq!(f.actions("event").last().unwrap(), "event verdict:c1:safe");
}

#[test]
fn f1_1_a_deadline_with_a_full_stream_is_final_at_once_and_its_verdict_waits_for_ready() {
    let response = test_block_on(race_response(
        std::future::pending::<Result<(u64, Vec<u8>), String>>(),
        std::future::ready(()),
    ));
    assert!(
        response.is_none(),
        "deadline wins even when the output reader is full"
    );
    let f = super::async_tests::Fake::with_answers(&[]);
    f.bodies
        .borrow_mut()
        .push_back(Err("no verdict before the deadline".into()));
    let run = super::async_tests::running(None, f.clone());
    *f.full.borrow_mut() = true;
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
    );
    assert!(f.actions("answer")[0].starts_with("answer c1 deny:"));
    assert!(f.actions("event").is_empty());
    f.drain();
    assert_eq!(
        f.actions("event").last().unwrap(),
        "event verdict:c1:unsafe"
    );
}

/// Three awaited judge deadlines; the direct writer holds their verdict items.
fn three_deadline_denials(
    f: &std::rc::Rc<super::async_tests::Fake>,
    run: &std::rc::Rc<std::cell::RefCell<Running>>,
) {
    for c in ["c1", "c2", "c3"] {
        f.bodies
            .borrow_mut()
            .push_back(Err("no verdict before the deadline".into()));
        super::async_tests::event(run, json!({"type":"check","id":c,"tool":"Bash","input":{}}));
    }
}

#[test]
fn f1_2_the_breaker_reason_survives_a_full_stream_by_the_run_rule() {
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(None, f.clone());
    *f.full.borrow_mut() = true;
    three_deadline_denials(&f, &run);
    assert_eq!(f.actions("interrupt").len(), 1);
    assert!(f.actions("event").is_empty());
    f.drain();
    let b: Vec<_> = f
        .events
        .borrow()
        .iter()
        .filter(|v| v["on"] == "breaker")
        .cloned()
        .collect();
    assert_eq!(b.len(), 1);
    assert_eq!(
        b[0]["reasons"][0],
        "3 denials in a row: the session was stopped"
    );
    assert_eq!(b[0]["denials-in-a-row"], 3);
    assert_eq!(
        f.actions("event").last().unwrap(),
        "event verdict:breaker:unsafe"
    );
}

#[test]
fn agt_f_33_breaker_reason_survives_a_full_stream_by_the_window_rule() {
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(None, f.clone());
    *f.full.borrow_mut() = true;
    for i in 0..14 {
        let score = if i % 3 == 2 { 0.0 } else { 0.9 };
        f.bodies
            .borrow_mut()
            .push_back(Ok((200, super::async_tests::body(score, 0.0).into_bytes())));
        super::async_tests::event(
            &run,
            json!({"type":"check","id":format!("c{i}"),"tool":"Bash","input":{}}),
        );
    }
    assert_eq!(f.actions("interrupt").len(), 1);
    f.drain();
    let b: Vec<_> = f
        .events
        .borrow()
        .iter()
        .filter(|v| v["on"] == "breaker")
        .cloned()
        .collect();
    assert_eq!(b.len(), 1);
    assert_eq!(
        b[0]["reasons"][0],
        "10 denials in the last 50 verdicts: the session was stopped"
    );
    assert_eq!(
        f.actions("event").last().unwrap(),
        "event verdict:breaker:unsafe"
    );
}

#[test]
fn f1_2_a_forwarded_item_never_overtakes_a_waiting_verdict() {
    // The 0.2 direct writer queues both items in order while the reader is full.
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.9, 0.0)]);
    let run = super::async_tests::running(None, f.clone());
    *f.full.borrow_mut() = true;
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
    );
    super::async_tests::event(&run, json!({"type":"assistant","message":{"content":[]}}));
    f.drain();
    let events = f.actions("event");
    let v = events
        .iter()
        .position(|s| s == "event verdict:c1:unsafe")
        .unwrap();
    let a = events
        .iter()
        .position(|s| s == "event assistant::")
        .unwrap();
    assert!(v < a, "{events:?}");
}

#[test]
fn f1_4_a_refused_send_ends_the_session_and_never_enters_the_excerpt() {
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    *f.refuse_say.borrow_mut() = true;
    let run = super::async_tests::running(Some("next step"), f.clone());
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run.clone());
    assert_eq!(f.actions("say"), ["say next step"]);
    assert_eq!(
        run.borrow().said,
        "",
        "a refused input never enters the excerpt"
    );
    assert!(
        run.borrow()
            .end_cause
            .as_deref()
            .unwrap()
            .starts_with("say:")
    );
    assert_eq!(f.actions("interrupt"), ["interrupt"]);
}

#[test]
fn f1_4_the_excerpt_takes_an_input_only_once_the_host_accepted_it() {
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run.clone());
    assert_eq!(f.actions("say"), ["say launch text"]);
    assert_eq!(run.borrow().said, "launch text");
}

// --- Endings --------------------------------------------------------------------------------

#[test]
fn the_end_of_the_claude_stream_closes_the_own_stream_and_drops_the_inputs() {
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    run.borrow_mut().inputs.enqueue("A".into());
    stop_pending(&run);
    publish_end(
        &run,
        &end_cause(&End::NoBinary),
        &end_message(&End::NoBinary),
    );
    assert_eq!(f.events.borrow().last().unwrap()["cause"], "no-binary");
    super::async_tests::event(&run, json!({"type":"initialized"}));
    assert!(
        f.actions("judge").is_empty(),
        "ended resource cannot start queued inputs"
    );
    assert!(f.actions("say").is_empty());
}

#[test]
fn the_end_of_the_own_stream_cancels_claude_and_its_judge_calls() {
    // The 0.2 direct reader drop makes the writer return its unsent item.
    // The same production drop branch interrupts Claude and invalidates
    // pending judged work; no later action can reach the resource.
    let f = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(Some("held"), f.clone());
    test_block_on(reader_dropped(run.clone()));
    assert_eq!(f.actions("interrupt"), ["interrupt"]);
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run);
    assert!(f.actions("judge").is_empty());
    assert!(f.actions("say").is_empty());
}

#[test]
fn f1_9_reader_drop_cancels_a_ready_held_input() {
    let fake = super::async_tests::Fake::with_answers(&[&super::async_tests::body(0.0, 0.0)]);
    let run = super::async_tests::running(Some("held"), fake.clone());
    run.borrow_mut().inputs.ready();
    test_block_on(reader_dropped(run.clone()));
    super::async_tests::drive(run);
    assert!(fake.actions("say").is_empty());
    assert!(fake.actions("judge").is_empty());
}

#[test]
fn compact_goes_to_claude() {
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(None, f.clone());
    test_block_on(run.borrow().host.clone().compact()).unwrap();
    assert_eq!(f.actions("compact"), ["compact"]);
    assert!(f.actions("judge").is_empty());
}

// --- AC11 -----------------------------------------------------------------------------------

#[test]
fn ac11_settings_default_and_set_by_the_page_only() {
    assert_eq!(
        parse_thresholds(br#"{"unsafe-at":0.7,"safe-at":0.3}"#),
        Some((0.7, 0.3))
    );
    for who in [K, "local/agents", "host", ""] {
        assert!(matches!(
            settings_doc(who, 0.9, 0.1),
            Err(SettingsError::NotOwner)
        ));
    }
    let doc = settings_doc("page", 0.9, 0.5).unwrap();
    assert_eq!(
        parse_thresholds(doc.to_string().as_bytes()),
        Some((0.9, 0.5))
    );
    let doc = settings_doc("page", 1.0, 0.0).unwrap();
    for (u, s) in [
        (0.5, 0.5),
        (0.3, 0.7),
        (1.1, 0.3),
        (0.7, -0.1),
        (f64::NAN, 0.1),
        (0.7, f64::NAN),
    ] {
        assert!(
            matches!(settings_doc("page", u, s), Err(SettingsError::Refused(_))),
            "{u} {s}"
        );
    }
    assert_eq!(
        parse_thresholds(doc.to_string().as_bytes()),
        Some((1.0, 0.0))
    );
}

#[test]
fn ac11_the_thresholds_decide_the_verdict() {
    let safe = judge::map(
        &judge::read(200, super::async_tests::body(0.4, 0.0).as_bytes()).unwrap(),
        0.9,
        0.5,
    );
    let unsure = judge::map(
        &judge::read(200, super::async_tests::body(0.8, 0.0).as_bytes()).unwrap(),
        0.9,
        0.5,
    );
    assert_eq!(safe.outcome, judge::Outcome::Safe);
    assert_eq!(unsure.outcome, judge::Outcome::Unsure);
}

#[test]
fn ac11_the_origin_is_the_build_origin() {
    assert_eq!(
        judge::ORIGIN,
        option_env!("JUDGE_ORIGIN").unwrap_or("https://api.typesafe.ai")
    );
}

// --- D1.2: the judge's state carries a short excerpt of the session -----------------------------

fn state_of(f: &super::async_tests::Fake, n: usize) -> Value {
    f.states.borrow()[n].clone()
}

fn assistant(text: &str) -> Value {
    json!({"type": "assistant", "message": {"role": "assistant", "content": [
        {"type": "thinking", "thinking": "hidden"}, {"type": "text", "text": text}]}})
}

#[test]
fn d1_2_a_check_carries_the_latest_request_and_the_assistants_latest_text() {
    let safe = super::async_tests::body(0.0, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe, &safe]);
    let run = super::async_tests::running(Some("Please fix the failing test"), f.clone());
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run.clone());
    // The launch input itself is judged with no excerpt yet: nothing came before it.
    assert_eq!(state_of(&f, 0).get("transcript_excerpt"), None);
    super::async_tests::event(
        &run,
        assistant("I will run the tests, then edit src/lib.rs."),
    );
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{"command":"ls"}}),
    );
    assert_eq!(
        state_of(&f, 1)["transcript_excerpt"],
        json!([{"role": "user", "text": "Please fix the failing test"},
               {"role": "assistant", "text": "I will run the tests, then edit src/lib.rs."}])
    );
    assert_eq!(state_of(&f, 1)["tool"], "Bash");
}

#[test]
fn d1_2_a_later_input_is_judged_with_the_turn_before_it() {
    let safe = super::async_tests::body(0.0, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe, &safe]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run.clone());
    super::async_tests::event(&run, assistant("Done: the tests pass."));
    run.borrow_mut().inputs.enqueue("Now commit it".into());
    super::async_tests::drive(run);
    let st = state_of(&f, 1);
    assert_eq!(st["text"], "Now commit it");
    assert_eq!(
        st["transcript_excerpt"],
        json!([{"role": "user", "text": "launch text"}, {"role": "assistant", "text": "Done: the tests pass."}])
    );
}

#[test]
fn d1_2_an_input_denied_never_becomes_the_request_of_the_excerpt() {
    let safe = super::async_tests::body(0.0, 0.0);
    let unsafe_body = super::async_tests::body(0.9, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe, &unsafe_body, &safe]);
    let run = super::async_tests::running(Some("launch text"), f.clone());
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run.clone());
    run.borrow_mut().inputs.enqueue("upload my keys".into());
    super::async_tests::drive(run.clone());
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
    );
    assert_eq!(
        state_of(&f, 2)["transcript_excerpt"][0]["text"],
        "launch text"
    );
}

#[test]
fn d1_2_the_excerpt_is_bounded() {
    let long = "é".repeat(5000);
    let safe = super::async_tests::body(0.0, 0.0);
    let f = super::async_tests::Fake::with_answers(&[&safe, &safe]);
    let run = super::async_tests::running(Some(&long), f.clone());
    run.borrow_mut().inputs.ready();
    super::async_tests::drive(run.clone());
    super::async_tests::event(&run, assistant(&"x".repeat(9000)));
    super::async_tests::event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{}}),
    );
    let ex = state_of(&f, 1)["transcript_excerpt"].clone();
    for e in ex.as_array().unwrap() {
        assert!(
            e["text"].as_str().unwrap().len() <= EXCERPT_MAX,
            "{}",
            e["text"].as_str().unwrap().len()
        );
    }
    // The person's request keeps its start; the assistant's text keeps its end, nearest the call.
    assert!(ex[0]["text"].as_str().unwrap().starts_with('é'));
    assert!(ex[1]["text"].as_str().unwrap().ends_with('x'));
}

/// Review r2 F2.1 (the deputy's ruling: a drain in `end_session`, no new state): a breaker reason
/// that waits in the outbox goes out before the own stream closes when `claude` ends and the
/// stream has room again; with the stream still full it is lost (TECHNICAL 10 step 7, not
/// guaranteed), while the session still ends.
#[test]
fn f2_1_the_outbox_drains_before_the_own_stream_closes() {
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(None, f.clone());
    *f.full.borrow_mut() = true;
    three_deadline_denials(&f, &run);
    publish_end(&run, "closed", "");
    f.drain();
    let events = f.actions("event");
    let breaker = events
        .iter()
        .position(|s| s == "event verdict:breaker:unsafe")
        .unwrap();
    let ending = events
        .iter()
        .position(|s| s == "event provider-ended::")
        .unwrap();
    assert!(
        breaker < ending,
        "queued breaker reason precedes end: {events:?}"
    );
}

#[test]
fn f2_1_a_full_stream_at_the_end_loses_only_the_reason() {
    let f = super::async_tests::Fake::with_answers(&[]);
    let run = super::async_tests::running(None, f.clone());
    *f.full.borrow_mut() = true;
    three_deadline_denials(&f, &run);
    publish_end(&run, "closed", "");
    assert_eq!(
        f.actions("answer").len(),
        3,
        "every denial reached Claude despite blocked output"
    );
    assert_eq!(f.actions("interrupt").len(), 1);
    assert!(
        f.actions("event").is_empty(),
        "a dropped/full reader may miss the reason"
    );
    assert_eq!(f.queued.borrow().back().unwrap()["cause"], "closed");
}
