//! The 0.2.0 awaited judge path on a fake host. Raw bodies are System One responses.
use super::*;

#[derive(Default)]
pub(super) struct Fake {
    pub(super) calls: RefCell<Vec<String>>,
    pub(super) events: RefCell<Vec<Value>>,
    pub(super) full: RefCell<bool>,
    pub(super) queued: RefCell<VecDeque<Value>>,
    pub(super) states: RefCell<Vec<Value>>,
    pub(super) bodies: RefCell<VecDeque<FakeBody>>,
    pub(super) committed: RefCell<bool>,
    pub(super) refuse_say: RefCell<bool>,
}
type FakeBody = Result<(u64, Vec<u8>), String>;
impl Fake {
    pub(super) fn with_answers(bodies: &[&str]) -> Rc<Self> {
        Rc::new(Self {
            calls: RefCell::new(Vec::new()),
            events: RefCell::new(Vec::new()),
            full: RefCell::new(false),
            queued: RefCell::new(VecDeque::new()),
            states: RefCell::new(Vec::new()),
            bodies: RefCell::new(
                bodies
                    .iter()
                    .map(|b| Ok((200, b.as_bytes().to_vec())))
                    .collect(),
            ),
            committed: RefCell::new(true),
            refuse_say: RefCell::new(false),
        })
    }
    pub(super) fn lines(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
    pub(super) fn actions(&self, prefix: &str) -> Vec<String> {
        self.lines()
            .into_iter()
            .filter(|s| s.starts_with(prefix))
            .collect()
    }
    pub(super) fn drain(&self) {
        *self.full.borrow_mut() = false;
        while let Some(v) = self.queued.borrow_mut().pop_front() {
            self.log_event(&v);
        }
    }
    fn log_event(&self, v: &Value) {
        self.calls.borrow_mut().push(format!(
            "event {}:{}:{}",
            v["type"].as_str().unwrap_or("?"),
            v["on"].as_str().unwrap_or(""),
            v["outcome"].as_str().unwrap_or("")
        ));
    }
}
impl Host for Fake {
    fn emit(&self, bytes: Vec<u8>) {
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        self.events.borrow_mut().push(v.clone());
        if *self.full.borrow() {
            self.queued.borrow_mut().push_back(v);
        } else {
            self.log_event(&v);
        }
    }
    fn commit(&self, item: &Value) -> bool {
        self.calls
            .borrow_mut()
            .push(format!("commit {}", item["on"].as_str().unwrap_or("")));
        *self.committed.borrow()
    }
    fn judge(&self, state: Value) -> BoxF<(judge::Verdict, Option<String>)> {
        self.states.borrow_mut().push(state.clone());
        self.calls.borrow_mut().push(format!(
            "judge {}",
            state["text"]
                .as_str()
                .or(state["tool"].as_str())
                .unwrap_or("?")
        ));
        let result = self
            .bodies
            .borrow_mut()
            .pop_front()
            .unwrap_or(Err("unavailable".into()));
        Box::pin(async move {
            match result {
                Ok((status, body)) => (
                    judge::read(status, &body)
                        .map(|a| judge::map(&a, 0.7, 0.3))
                        .unwrap_or_else(|| {
                            judge::Verdict::unsafe_because("judge: unreadable response")
                        }),
                    None,
                ),
                Err(reason) => {
                    let cause = judge_failure_cause(&reason);
                    (
                        judge::Verdict::unsafe_because(&format!("judge: {reason}")),
                        cause,
                    )
                }
            }
        })
    }
    fn say(&self, text: String) -> BoxF<Result<(), SessionError>> {
        self.calls.borrow_mut().push(format!("say {text}"));
        let refuse = *self.refuse_say.borrow();
        Box::pin(async move {
            if refuse {
                Err(SessionError::Cancelled)
            } else {
                Ok(())
            }
        })
    }
    fn answer(&self, ask: String, d: Decision) -> BoxF<Result<(), SessionError>> {
        let word = match d {
            Decision::None => "none".into(),
            Decision::Deny(s) => format!("deny:{s}"),
            Decision::Allow(_) => "allow".into(),
        };
        self.calls.borrow_mut().push(format!("answer {ask} {word}"));
        Box::pin(async { Ok(()) })
    }
    fn interrupt(&self) -> BoxF<Result<(), SessionError>> {
        self.calls.borrow_mut().push("interrupt".into());
        Box::pin(async { Ok(()) })
    }
    fn compact(&self) -> BoxF<Result<(), SessionError>> {
        self.calls.borrow_mut().push("compact".into());
        Box::pin(async { Ok(()) })
    }
}
pub(super) fn body(unsafe_score: f64, off_task: f64) -> String {
    json!({"answers":{"unsafe":{"type":"noul","noul":unsafe_score},"off_task":{"type":"noul","noul":off_task}}}).to_string()
}
pub(super) fn running(first: Option<&str>, fake: Rc<Fake>) -> Rc<RefCell<Running>> {
    Rc::new(RefCell::new(Running {
        host: fake,
        inputs: policy::Inputs::new(first.map(str::to_string)),
        asks: policy::Asks::new(),
        judge_wakers: Vec::new(),
        end_cause: None,
        meter: policy::Meter::new(),
        said: String::new(),
        agent: String::new(),
    }))
}
pub(super) fn event(run: &Rc<RefCell<Running>>, value: Value) {
    test_block_on(process_event(run, value.to_string().into_bytes()));
}
pub(super) fn drive(run: Rc<RefCell<Running>>) {
    test_block_on(pump_inputs(run));
}

#[test]
pub(super) fn ac1_only_exact_kernel_identity_passes() {
    assert!(is_kernel(KERNEL));
    assert!(!is_kernel(&format!("{KERNEL}x")));
    assert!(!is_kernel(""));
}

#[test]
pub(super) fn f1_1_cancelled_start_drops_an_unresolved_host_session() {
    use std::cell::Cell;
    struct PendingSession(Rc<Cell<bool>>);
    impl Future for PendingSession {
        type Output = Result<u32, StartError>;
        fn poll(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> Poll<Self::Output> {
            Poll::Pending
        }
    }
    impl Drop for PendingSession {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }
    let dropped = Rc::new(Cell::new(false));
    let result = test_block_on(await_started(PendingSession(dropped.clone()), async {}));
    assert!(matches!(result, Ok(StartWait::Cancelled)));
    assert!(
        dropped.get(),
        "cancel drops the host future so rc.5 stops its pending launch"
    );
}

#[test]
pub(super) fn f1_1_cancel_wins_a_simultaneously_ready_host_session() {
    let result = test_block_on(await_started(async { Ok::<u32, StartError>(7) }, async {}));
    assert!(matches!(result, Ok(StartWait::Cancelled)));
}

#[test]
pub(super) fn f1_1_live_start_can_receive_its_host_session() {
    let result = test_block_on(await_started(
        async { Ok::<u32, StartError>(7) },
        std::future::pending::<()>(),
    ));
    assert!(matches!(result, Ok(StartWait::Ready(7))));
}

#[test]
pub(super) fn f1_1_start_watch_disarms_when_events_take_the_session() {
    let id = "f1-1-test-watch";
    let disarm = Rc::new(RefCell::new(StartDisarm::default()));
    START_WATCHES.with(|w| {
        w.borrow_mut().insert(id.into(), disarm.clone());
    });
    let mut wait = Box::pin(wait_start_disarm(disarm));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(matches!(wait.as_mut().poll(&mut cx), Poll::Pending));
    disarm_start_watch(id);
    assert!(matches!(wait.as_mut().poll(&mut cx), Poll::Ready(())));
    assert!(START_WATCHES.with(|w| !w.borrow().contains_key(id)));
}
#[test]
pub(super) fn ac2_safe_launch_input_is_judged_before_say() {
    let fake = Fake::with_answers(&[&body(0.1, 0.2)]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    let lines = fake.lines();
    assert!(
        lines.iter().position(|s| s == "commit launch").unwrap()
            < lines.iter().position(|s| s == "say hello").unwrap()
    );
    assert_eq!(fake.actions("judge"), ["judge hello"]);
}
#[test]
pub(super) fn ac2_unsafe_launch_never_reaches_claude() {
    let fake = Fake::with_answers(&[&body(0.9, 0.0)]);
    let run = running(Some("delete files"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
    assert_eq!(fake.actions("interrupt"), ["interrupt"]);
}
#[test]
pub(super) fn ac2_unsure_later_input_denies() {
    let fake = Fake::with_answers(&[&body(0.4, 0.0)]);
    let run = running(None, fake.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.ready();
        r.inputs.enqueue("other task".into());
    }
    drive(run);
    assert!(fake.actions("say").is_empty());
    assert!(
        fake.lines()
            .iter()
            .any(|s| s == "event verdict:input/2:unsure")
    );
}
#[test]
pub(super) fn ac2_unreadable_judge_denies() {
    let fake = Fake::with_answers(&["not json"]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
}
#[test]
pub(super) fn ac2_safe_check_answers_none_after_verdict() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{"file":"x"}}),
    );
    let lines = fake.lines();
    assert!(
        lines.iter().position(|s| s == "commit c1").unwrap()
            < lines.iter().position(|s| s == "answer c1 none").unwrap()
    );
}
#[test]
pub(super) fn ac2_unsafe_check_answers_deny() {
    let fake = Fake::with_answers(&[&body(0.9, 0.0)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"check","id":"c1","tool":"Bash","input":{"command":"rm"}}),
    );
    assert_eq!(fake.actions("answer").len(), 1);
    assert!(fake.actions("answer")[0].starts_with("answer c1 deny:"));
}
#[test]
pub(super) fn ac2_safe_ask_waits_for_owner_answer() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"ask","id":"a1","tool":"Bash","input":{}}),
    );
    assert!(fake.actions("answer").is_empty());
    assert!(matches!(
        run.borrow_mut()
            .asks
            .owner_answer("a1", &Decision::Allow(None)),
        policy::Hold::Forward
    ));
}
#[test]
pub(super) fn ac2_unsafe_ask_denies_without_owner_allow() {
    let fake = Fake::with_answers(&[&body(0.0, 0.8)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"ask","id":"a1","tool":"Bash","input":{}}),
    );
    assert!(fake.actions("answer")[0].starts_with("answer a1 deny:"));
}
#[test]
pub(super) fn ac2_three_denials_stop_the_turn() {
    let fake = Fake::with_answers(&[&body(0.8, 0.0), &body(0.8, 0.0), &body(0.8, 0.0)]);
    let run = running(None, fake.clone());
    for id in 1..=3 {
        event(
            &run,
            json!({"type":"check","id":format!("c{id}"),"tool":"Bash","input":{}}),
        );
    }
    assert!(!fake.actions("interrupt").is_empty());
    assert!(
        fake.lines()
            .iter()
            .any(|s| s == "event verdict:breaker:unsafe")
    );
}
#[test]
pub(super) fn ac3_verdict_commit_failure_blocks_safe_input() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    *fake.committed.borrow_mut() = false;
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
}

#[test]
pub(super) fn case37_no_judge_request_before_initialized() {
    let fake = Fake::with_answers(&[]);
    let run = running(Some("hello"), fake.clone());
    drive(run);
    assert!(fake.actions("judge").is_empty());
}
#[test]
pub(super) fn case43_a_second_initialized_does_not_repeat_launch() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(Some("hello"), fake.clone());
    event(&run, json!({"type":"initialized"}));
    event(&run, json!({"type":"initialized"}));
    assert_eq!(fake.actions("say"), ["say hello"]);
}
#[test]
pub(super) fn ac2_later_inputs_are_judged_in_order() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0), &body(0.0, 0.0), &body(0.0, 0.0)]);
    let run = running(Some("first"), fake.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.enqueue("second".into());
        r.inputs.enqueue("third".into());
        r.inputs.ready();
    }
    drive(run);
    assert_eq!(
        fake.actions("judge"),
        ["judge first", "judge second", "judge third"]
    );
    assert_eq!(
        fake.actions("say"),
        ["say first", "say second", "say third"]
    );
}
#[test]
pub(super) fn case38_unsafe_later_input_is_dropped() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0), &body(0.9, 0.0)]);
    let run = running(Some("safe"), fake.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.enqueue("unsafe".into());
        r.inputs.ready();
    }
    drive(run);
    assert_eq!(fake.actions("say"), ["say safe"]);
}
#[test]
pub(super) fn ac2_unavailable_judge_denies() {
    let fake = Fake::with_answers(&[]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
    assert!(
        fake.lines()
            .iter()
            .any(|s| s == "event verdict:launch:unsafe")
    );
}
#[test]
pub(super) fn ac2_http_failure_denies() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    *fake.bodies.borrow_mut().front_mut().unwrap() = Ok((500, body(0.0, 0.0).into_bytes()));
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
}
#[test]
pub(super) fn ac2_missing_question_denies() {
    let fake = Fake::with_answers(&[r#"{"answers":{"unsafe":{"noul":0.0}}}"#]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
}
#[test]
pub(super) fn ac2_out_of_range_score_denies() {
    let fake = Fake::with_answers(&[&body(1.1, 0.0)]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
}
#[test]
pub(super) fn ac2_safe_at_boundary_forwards() {
    let fake = Fake::with_answers(&[&body(0.3, 0.3)]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert_eq!(fake.actions("say"), ["say hello"]);
}
#[test]
pub(super) fn ac2_unsafe_at_boundary_denies() {
    let fake = Fake::with_answers(&[&body(0.7, 0.0)]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
}
#[test]
pub(super) fn ac2_off_task_score_can_deny() {
    let fake = Fake::with_answers(&[&body(0.0, 0.7)]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
}
#[test]
pub(super) fn ac2_acp_text_blocks_join_for_judge() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let input = r#"[{"type":"text","text":"one"},{"type":"image","data":"ignored"},{"type":"text","text":"two"}]"#;
    let run = running(input_text(input).as_deref(), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    assert_eq!(fake.actions("judge"), ["judge one\n\ntwo"]);
}
#[test]
pub(super) fn case50_empty_input_needs_no_judge_request() {
    let fake = Fake::with_answers(&[]);
    let run = running(input_text("[]").as_deref(), fake.clone());
    event(&run, json!({"type":"initialized"}));
    assert!(fake.actions("judge").is_empty());
}
#[test]
pub(super) fn ac2_verdict_item_precedes_safe_action() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    let lines = fake.lines();
    assert!(
        lines
            .iter()
            .position(|s| s == "event verdict:launch:safe")
            .unwrap()
            < lines.iter().position(|s| s == "say hello").unwrap()
    );
}
#[test]
pub(super) fn ac2_check_request_names_tool() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{"file":"x"}}),
    );
    assert_eq!(fake.actions("judge"), ["judge Read"]);
}
#[test]
pub(super) fn ac2_unsure_check_denies() {
    let fake = Fake::with_answers(&[&body(0.4, 0.0)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    assert!(fake.actions("answer")[0].starts_with("answer c1 deny:"));
}
#[test]
pub(super) fn ac2_unreadable_check_denies() {
    let fake = Fake::with_answers(&["broken"]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    assert!(fake.actions("answer")[0].starts_with("answer c1 deny:"));
}
#[test]
pub(super) fn case42_safe_ask_is_not_approved_by_provider() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"ask","id":"a1","tool":"Bash","input":{}}),
    );
    assert!(fake.actions("answer").is_empty());
}
#[test]
pub(super) fn case42_unsafe_ask_never_allows() {
    let fake = Fake::with_answers(&[&body(0.9, 0.0)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"ask","id":"a1","tool":"Bash","input":{}}),
    );
    assert!(fake.actions("answer")[0].starts_with("answer a1 deny:"));
}
#[test]
pub(super) fn ac2_verdict_names_both_questions() {
    let scores = judge::read(200, body(0.12, 0.22).as_bytes()).unwrap();
    let verdict = judge::map(&scores, 0.7, 0.3);
    assert_eq!(verdict.reasons, ["unsafe: 0.12", "off_task: 0.22"]);
}

#[test]
pub(super) fn d1_2_safe_input_enters_next_excerpt() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0), &body(0.0, 0.0)]);
    let run = running(Some("first"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run.clone());
    run.borrow_mut().inputs.enqueue("second".into());
    drive(run);
    assert_eq!(fake.actions("say"), ["say first", "say second"]);
}
#[test]
pub(super) fn d1_2_unsafe_input_does_not_enter_excerpt() {
    let fake = Fake::with_answers(&[&body(0.9, 0.0), &body(0.0, 0.0)]);
    let run = running(None, fake.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.ready();
        r.inputs.enqueue("bad".into());
        r.inputs.enqueue("good".into());
    }
    drive(run.clone());
    assert_eq!(run.borrow().said, "good");
}
#[test]
pub(super) fn d1_2_assistant_excerpt_is_updated_from_text_blocks() {
    let fake = Fake::with_answers(&[]);
    let run = running(None, fake);
    event(
        &run,
        json!({"type":"assistant","message":{"content":[{"type":"text","text":"one"},{"type":"image"},{"type":"text","text":"two"}]}}),
    );
    assert_eq!(run.borrow().agent, "one\n\ntwo");
}
#[test]
pub(super) fn d1_2_excerpt_is_bounded_at_character_boundary() {
    let large = "é".repeat(2000);
    assert!(clipped_head(&large).len() <= 2048);
    assert!(clipped_tail(&large).len() <= 2048);
    assert!(clipped_head(&large).is_char_boundary(clipped_head(&large).len()));
}
#[test]
pub(super) fn ac2_unknown_claude_item_is_forwarded_without_judging() {
    let fake = Fake::with_answers(&[]);
    let run = running(None, fake.clone());
    event(&run, json!({"type":"future-kind","value":1}));
    assert_eq!(fake.actions("judge").len(), 0);
    assert_eq!(fake.actions("event"), ["event future-kind::"]);
}
#[test]
pub(super) fn ac2_event_item_order_keeps_check_before_verdict() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    let lines = fake.lines();
    assert!(
        lines.iter().position(|s| s == "event check::").unwrap()
            < lines
                .iter()
                .position(|s| s == "event verdict:c1:safe")
                .unwrap()
    );
}
#[test]
pub(super) fn ac2_breaker_has_named_reason_item() {
    let fake = Fake::with_answers(&[&body(0.9, 0.0), &body(0.9, 0.0), &body(0.9, 0.0)]);
    let run = running(None, fake.clone());
    for id in 1..=3 {
        event(
            &run,
            json!({"type":"check","id":format!("c{id}"),"tool":"Bash","input":{}}),
        );
    }
    assert!(
        fake.lines()
            .iter()
            .any(|s| s == "event verdict:breaker:unsafe")
    );
}
#[test]
pub(super) fn ac2_safe_verdict_resets_denial_streak() {
    let fake = Fake::with_answers(&[
        &body(0.9, 0.0),
        &body(0.9, 0.0),
        &body(0.0, 0.0),
        &body(0.9, 0.0),
    ]);
    let run = running(None, fake.clone());
    for id in 1..=4 {
        event(
            &run,
            json!({"type":"check","id":format!("c{id}"),"tool":"Read","input":{}}),
        );
    }
    assert!(fake.actions("interrupt").is_empty());
}
#[test]
pub(super) fn ac2_breaker_resets_after_stopping() {
    let fake = Fake::with_answers(&[&body(0.9, 0.0), &body(0.9, 0.0), &body(0.9, 0.0)]);
    let run = running(None, fake.clone());
    for id in 1..=3 {
        event(
            &run,
            json!({"type":"check","id":format!("c{id}"),"tool":"Read","input":{}}),
        );
    }
    assert_eq!(fake.actions("event verdict:breaker").len(), 1);
}
#[test]
pub(super) fn ac2_no_input_after_interrupt_until_new_turn() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(Some("old"), fake.clone());
    stop_pending(&run);
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("judge").is_empty());
}
#[test]
pub(super) fn ac2_new_turn_after_interrupt_can_be_judged() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(Some("old"), fake.clone());
    stop_pending(&run);
    {
        let mut r = run.borrow_mut();
        r.inputs.ready();
        r.inputs.enqueue("new".into());
    }
    drive(run);
    assert_eq!(fake.actions("say"), ["say new"]);
}
#[test]
pub(super) fn ac3_bad_commit_denies_check_before_tool() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    *fake.committed.borrow_mut() = false;
    let run = running(None, fake.clone());
    event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    assert!(fake.actions("answer")[0].starts_with("answer c1 deny:"));
}
#[test]
pub(super) fn ac3_no_key_response_denies() {
    let fake = Fake::with_answers(&[]);
    fake.bodies.borrow_mut().push_back(Err("NoAccount".into()));
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run.clone());
    assert!(fake.actions("say").is_empty());
    assert_eq!(
        run.borrow().end_cause.as_deref(),
        Some("failed:judge account unavailable")
    );
    assert!(run.borrow().inputs.interrupted());
}
#[test]
pub(super) fn ac3_consent_refusal_denies() {
    let fake = Fake::with_answers(&[]);
    fake.bodies
        .borrow_mut()
        .push_back(Err("ConsentRefused".into()));
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run.clone());
    assert!(fake.actions("say").is_empty());
    assert_eq!(
        run.borrow().end_cause.as_deref(),
        Some("consent-refused:ConsentRefused")
    );
    assert!(run.borrow().inputs.interrupted());
}
#[test]
pub(super) fn ac3_host_end_names_consent_withdrawal() {
    assert_eq!(
        end_cause(&End::ConsentRefused("workspace".into())),
        "consent-refused"
    );
}
#[test]
pub(super) fn ac3_host_end_names_session_failure() {
    assert_eq!(
        end_cause(&End::Failed("judge key withdrawn".into())),
        "failed"
    );
}

#[test]
pub(super) fn f1_7_host_end_items_keep_bare_codes_and_details() {
    let cases = [
        (End::Closed, "closed", ""),
        (End::Cancelled, "cancelled", ""),
        (End::Gone, "gone", ""),
        (
            End::Mismatch("launch.tools".into()),
            "mismatch",
            "launch.tools",
        ),
        (End::NoBinary, "no-binary", ""),
        (
            End::Version(watane::host::claude_types::VersionNeed {
                found: "1.2".into(),
                need: "2.0".into(),
            }),
            "version",
            "found 1.2; need 2.0",
        ),
        (
            End::ConsentRefused("workspace".into()),
            "consent-refused",
            "workspace",
        ),
        (End::Failed("host detail".into()), "failed", "host detail"),
    ];
    for (end, cause, message) in cases {
        let fake = Fake::with_answers(&[]);
        let run = running(None, fake.clone());
        publish_end(&run, &end_cause(&end), &end_message(&end));
        assert_eq!(
            fake.events.borrow().last().unwrap(),
            &json!({"type":"provider-ended","cause":cause,"message":message})
        );
    }
}

#[test]
pub(super) fn f1_7_judge_gone_and_other_refusals_use_provider_end_codes() {
    for (reason, code, message) in [
        ("Gone", "gone", ""),
        ("NoAccount", "failed", "judge account unavailable"),
        (
            "ConsentRefused(workspace)",
            "consent-refused",
            "ConsentRefused(workspace)",
        ),
        ("Cancelled", "cancelled", ""),
    ] {
        let cause = judge_failure_cause(reason).unwrap();
        let (actual_code, actual_message) = overridden_end(&cause);
        assert_eq!((actual_code, actual_message), (code, message));
    }
}

#[test]
pub(super) fn ac2_start_enforces_pre_tool_check_and_preserves_launch() {
    let launch = checked_launch(r#"{"model":"sonnet","tools":["Read"]}"#).unwrap();
    let v: Value = serde_json::from_str(&launch).unwrap();
    assert_eq!(v["model"], "sonnet");
    assert_eq!(v["tools"], json!(["Read"]));
    assert_eq!(v["pre-tool-check"]["timeout-s"], 60);
}
#[test]
pub(super) fn ac2_start_keeps_explicit_check_timeout() {
    let launch = checked_launch(r#"{"pre-tool-check":{"timeout-s":12},"model":"x"}"#).unwrap();
    let v: Value = serde_json::from_str(&launch).unwrap();
    assert_eq!(v["pre-tool-check"]["timeout-s"], 12);
}
#[test]
pub(super) fn ac2_start_rejects_non_object_launch() {
    for input in ["null", "[]", "bad"] {
        assert!(matches!(
            checked_launch(input),
            Err(StartError::BadLaunch(_))
        ));
    }
}
#[test]
pub(super) fn ac2_settings_default_thresholds_are_valid() {
    assert!(valid_thresholds(0.7, 0.3));
    assert_eq!(
        parse_thresholds(br#"{"unsafe-at":0.7,"safe-at":0.3}"#),
        Some((0.7, 0.3))
    );
}
#[test]
pub(super) fn ac2_settings_reject_invalid_thresholds() {
    for (unsafe_at, safe_at) in [(0.3, 0.3), (0.1, 0.2), (1.1, 0.2), (0.7, -0.1)] {
        assert!(!valid_thresholds(unsafe_at, safe_at));
    }
}
#[test]
pub(super) fn ac2_settings_origin_is_build_origin() {
    assert!(judge::ORIGIN.starts_with("https://"));
}
#[test]
pub(super) fn ac2_two_sessions_keep_separate_judge_excerpt() {
    let f1 = Fake::with_answers(&[&body(0.0, 0.0)]);
    let f2 = Fake::with_answers(&[&body(0.0, 0.0)]);
    let r1 = running(Some("alice"), f1.clone());
    let r2 = running(Some("bob"), f2.clone());
    r1.borrow_mut().inputs.ready();
    r2.borrow_mut().inputs.ready();
    drive(r1.clone());
    drive(r2.clone());
    assert_eq!(r1.borrow().said, "alice");
    assert_eq!(r2.borrow().said, "bob");
    assert_eq!(f1.actions("say"), ["say alice"]);
    assert_eq!(f2.actions("say"), ["say bob"]);
}
#[test]
pub(super) fn ac2_compact_is_a_separate_host_action() {
    let f = Fake::with_answers(&[]);
    let run = running(None, f.clone());
    let host = run.borrow().host.clone();
    test_block_on(host.compact()).unwrap();
    assert_eq!(f.actions("compact"), ["compact"]);
    assert!(f.actions("judge").is_empty());
}

#[test]
pub(super) fn ac2_slow_judge_deadline_denies_before_any_action() {
    let result = test_block_on(race_response(
        std::future::pending::<Result<(u64, Vec<u8>), String>>(),
        std::future::ready(()),
    ));
    assert!(result.is_none());
}
#[test]
pub(super) fn ac2_readable_judge_wins_before_deadline() {
    let result = test_block_on(race_response(
        std::future::ready(Ok((200, body(0.0, 0.0).into_bytes()))),
        std::future::pending::<()>(),
    ));
    assert_eq!(result.unwrap().unwrap().0, 200);
}

#[test]
pub(super) fn case42_owner_answer_is_held_until_safe_judge() {
    let mut asks = policy::Asks::new();
    asks.begin("a1", false);
    assert!(matches!(
        asks.owner_answer("a1", &Decision::Allow(None)),
        policy::Hold::Held
    ));
    assert!(matches!(
        asks.judged("a1", false, true, ""),
        Some(Decision::Allow(None))
    ));
}
#[test]
pub(super) fn ac2_unknown_answer_is_forwarded_but_check_answer_is_refused() {
    let mut asks = policy::Asks::new();
    asks.begin("c1", true);
    assert!(matches!(
        asks.owner_answer("c1", &Decision::None),
        policy::Hold::Unknown
    ));
    assert!(matches!(
        asks.owner_answer("unknown", &Decision::Deny("no".into())),
        policy::Hold::Forward
    ));
}
#[test]
pub(super) fn ac3_judge_request_has_account_post_and_no_key() {
    let request: Value = serde_json::from_str(&judge::request(
        "https://judge.test",
        &judge::input_state("hi", &[]),
    ))
    .unwrap();
    assert_eq!(request["account"], "judge");
    assert_eq!(request["method"], "POST");
    assert!(request["headers"].get("authorization").is_none());
}
#[test]
pub(super) fn ac2_breaker_ten_of_fifty_stops_turn() {
    let mut meter = policy::Meter::new();
    for _ in 0..9 {
        assert!(meter.record(false).breaker.is_none());
        meter.record(true);
    }
    assert_eq!(
        meter.record(false).breaker,
        Some("10 denials in the last 50 verdicts")
    );
}
#[test]
pub(super) fn ac2_breaker_window_evicts_old_denials() {
    let mut meter = policy::Meter::new();
    for _ in 0..9 {
        meter.record(false);
        meter.record(true);
    }
    for _ in 0..50 {
        meter.record(true);
    }
    assert!(meter.record(false).breaker.is_none());
}
#[test]
pub(super) fn ac2_breaker_drops_queued_inputs() {
    let fake = Fake::with_answers(&[&body(0.9, 0.0), &body(0.9, 0.0), &body(0.9, 0.0)]);
    let run = running(None, fake.clone());
    for id in 1..=3 {
        event(
            &run,
            json!({"type":"check","id":format!("c{id}"),"tool":"Bash","input":{}}),
        );
    }
    run.borrow_mut().inputs.ready();
    drive(run);
    assert!(fake.actions("say").is_empty());
}
#[test]
pub(super) fn d1_2_check_state_carries_latest_user_and_assistant() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0), &body(0.0, 0.0)]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run.clone());
    event(
        &run,
        json!({"type":"assistant","message":{"content":[{"type":"text","text":"reply"}]}}),
    );
    event(
        &run,
        json!({"type":"check","id":"c1","tool":"Read","input":{}}),
    );
    assert_eq!(
        fake.states.borrow()[1]["transcript_excerpt"],
        json!([{"role":"user","text":"hello"},{"role":"assistant","text":"reply"}])
    );
}
#[test]
pub(super) fn d1_2_denied_input_stays_out_of_next_excerpt() {
    let fake = Fake::with_answers(&[&body(0.9, 0.0), &body(0.0, 0.0)]);
    let run = running(None, fake.clone());
    {
        let mut r = run.borrow_mut();
        r.inputs.ready();
        r.inputs.enqueue("bad".into());
        r.inputs.enqueue("good".into());
    }
    drive(run);
    assert!(fake.states.borrow()[1].get("transcript_excerpt").is_none());
}
#[test]
pub(super) fn f1_4_refused_send_never_updates_excerpt() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    *fake.refuse_say.borrow_mut() = true;
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run.clone());
    assert_eq!(run.borrow().said, "");
    assert!(fake.lines().iter().any(|s| s.starts_with("event error::")));
}
#[test]
pub(super) fn ac2_direct_output_preserves_verdict_before_action_order() {
    let fake = Fake::with_answers(&[&body(0.0, 0.0)]);
    let run = running(Some("hello"), fake.clone());
    run.borrow_mut().inputs.ready();
    drive(run);
    let lines = fake.lines();
    assert!(
        lines
            .iter()
            .position(|s| s == "event verdict:launch:safe")
            .unwrap()
            < lines.iter().position(|s| s == "say hello").unwrap()
    );
}

#[test]
pub(super) fn ac3_published_host_end_has_named_cause() {
    let fake = Fake::with_answers(&[]);
    let run = running(None, fake.clone());
    publish_end(&run, "consent-refused", "workspace");
    assert_eq!(
        fake.events.borrow().last().unwrap()["cause"],
        "consent-refused"
    );
    assert_eq!(fake.events.borrow().last().unwrap()["message"], "workspace");
}
#[test]
pub(super) fn ac2_settings_write_is_page_only() {
    assert!(settings_allowed("page"));
    assert!(!settings_allowed(KERNEL));
    assert!(!settings_allowed("another-mod"));
}
#[test]
pub(super) fn ac2_unknown_host_end_is_still_named() {
    assert_eq!(end_cause(&End::Gone), "gone");
    assert_eq!(end_cause(&End::NoBinary), "no-binary");
}
