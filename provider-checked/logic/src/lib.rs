//! Checked Claude provider. Host resources and judge requests remain inside this long-lived instance.
wit_bindgen::generate!({ path: "../wit", world: "claude-code-checked", generate_all });

mod judge;
mod policy;

use exports::mods::claude_code::sessions::Started;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Poll, Waker};
use watane::host::agent_tools::{self, Toolset};
use watane::host::claude_session::Session as ClaudeSession;
use watane::host::claude_types::{BadLaunch, Decision, End, Progress, SessionError, StartError};
use wit_bindgen::rt::async_support::spawn_local;

const KERNEL: &str = match option_env!("AGENT_KERNEL_IDENTITY") {
    Some(v) => v,
    None => "local/agent",
};
const EXCERPT_MAX: usize = 2048;
static NEXT: AtomicU64 = AtomicU64::new(1);

thread_local! { static SESSIONS: RefCell<BTreeMap<String, Rc<RefCell<Running>>>> = const { RefCell::new(BTreeMap::new()) }; }
thread_local! { static START_WATCHES: RefCell<BTreeMap<String, Rc<RefCell<StartDisarm>>>> = const { RefCell::new(BTreeMap::new()) }; }
thread_local! { static CONSENTS: RefCell<BTreeMap<String, Option<String>>> = const { RefCell::new(BTreeMap::new()) }; }

struct ConsentGuard(String);
impl Drop for ConsentGuard {
    fn drop(&mut self) {
        CONSENTS.with(|s| s.borrow_mut().remove(&self.0));
    }
}

fn note_consent(request: &str, what: String) {
    CONSENTS.with(|s| {
        if let Some(slot) = s.borrow_mut().get_mut(request) {
            *slot = Some(what);
        }
    });
}

fn consent_for(who: &str, request: &str) -> Option<String> {
    is_kernel(who)
        .then(|| CONSENTS.with(|s| s.borrow().get(request).cloned().flatten()))
        .flatten()
}

#[derive(Default)]
struct StartDisarm {
    done: bool,
    waker: Option<Waker>,
}

async fn wait_start_disarm(disarm: Rc<RefCell<StartDisarm>>) {
    std::future::poll_fn(|cx| {
        let mut state = disarm.borrow_mut();
        if state.done {
            Poll::Ready(())
        } else {
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await
}

fn disarm_start_watch(id: &str) {
    let disarm = START_WATCHES.with(|w| w.borrow_mut().remove(id));
    if let Some(disarm) = disarm {
        let mut state = disarm.borrow_mut();
        state.done = true;
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
    }
}

fn watch_start(id: String, run: Rc<RefCell<Running>>) {
    let disarm = Rc::new(RefCell::new(StartDisarm::default()));
    START_WATCHES.with(|w| {
        w.borrow_mut().insert(id.clone(), disarm.clone());
    });
    drop(spawn_local(async move {
        let mut cancelled = Box::pin(watane::host::caller::on_cancel());
        let mut disarmed = Box::pin(wait_start_disarm(disarm));
        let was_cancelled = std::future::poll_fn(|cx| {
            if disarmed.as_mut().poll(cx).is_ready() {
                return Poll::Ready(false);
            }
            if cancelled.as_mut().poll(cx).is_ready() {
                return Poll::Ready(true);
            }
            Poll::Pending
        })
        .await;
        if was_cancelled {
            START_WATCHES.with(|w| {
                w.borrow_mut().remove(&id);
            });
            SESSIONS.with(|s| {
                s.borrow_mut().remove(&id);
            });
            STREAMS.with(|s| {
                s.borrow_mut().remove(&id);
            });
            reader_dropped(run).await;
        }
    }));
}

struct Running {
    host: Rc<dyn Host>,
    inputs: policy::Inputs,
    asks: policy::Asks,
    judge_wakers: Vec<Waker>,
    end_cause: Option<String>,
    meter: policy::Meter,
    said: String,
    agent: String,
}

type BoxF<T> = Pin<Box<dyn Future<Output = T>>>;
trait Host {
    fn emit(&self, bytes: Vec<u8>);
    fn commit(&self, item: &Value) -> bool;
    fn judge(&self, state: Value) -> BoxF<(judge::Verdict, Option<String>)>;
    fn say(&self, text: String) -> BoxF<Result<(), SessionError>>;
    fn answer(&self, ask: String, d: Decision) -> BoxF<Result<(), SessionError>>;
    fn interrupt(&self) -> BoxF<Result<(), SessionError>>;
    fn compact(&self) -> BoxF<Result<(), SessionError>>;
}
struct Output {
    writer: Option<wit_bindgen::rt::async_support::StreamWriter<Vec<u8>>>,
    queue: VecDeque<Vec<u8>>,
    writing: bool,
    closed: bool,
}
#[derive(Clone)]
struct RealHost {
    claude: Rc<ClaudeSession>,
    _tools: Option<Rc<Toolset>>,
    output: Rc<RefCell<Output>>,
    id: String,
}
impl Host for RealHost {
    fn emit(&self, bytes: Vec<u8>) {
        let launch = {
            let mut out = self.output.borrow_mut();
            if out.closed {
                return;
            }
            out.queue.push_back(bytes);
            if out.writing {
                false
            } else {
                out.writing = true;
                true
            }
        };
        if launch {
            write_output(self.output.clone(), Rc::new(self.clone()));
        }
    }
    fn commit(&self, item: &Value) -> bool {
        let key = format!("verdict/{}", self.id);
        watane::host::state::put(&key, item.to_string().as_bytes()).is_ok()
            && watane::host::state::commit().is_ok()
    }
    fn judge(&self, state: Value) -> BoxF<(judge::Verdict, Option<String>)> {
        Box::pin(async move { real_judge_step(state).await })
    }
    fn say(&self, text: String) -> BoxF<Result<(), SessionError>> {
        let claude = self.claude.clone();
        Box::pin(async move { claude.say(text).await })
    }
    fn answer(&self, ask: String, d: Decision) -> BoxF<Result<(), SessionError>> {
        let claude = self.claude.clone();
        Box::pin(async move { claude.answer(ask, d).await })
    }
    fn interrupt(&self) -> BoxF<Result<(), SessionError>> {
        let claude = self.claude.clone();
        Box::pin(async move { claude.interrupt().await })
    }
    fn compact(&self) -> BoxF<Result<(), SessionError>> {
        let claude = self.claude.clone();
        Box::pin(async move { claude.compact().await })
    }
}

fn owner() -> bool {
    watane::host::caller::identity().is_ok_and(|who| is_kernel(&who))
}
fn is_kernel(who: &str) -> bool {
    who.as_bytes() == KERNEL.as_bytes()
}
fn events_error(code: &str) -> Vec<u8> {
    let message = if code == "not-owner" {
        "caller is not the kernel"
    } else {
        ""
    };
    json!({"type":"error", "code":code, "message":message})
        .to_string()
        .into_bytes()
}
trait OwnerRefusal {
    fn not_owner() -> Self;
}
impl OwnerRefusal for StartError {
    fn not_owner() -> Self {
        StartError::NotOwner
    }
}
impl OwnerRefusal for SessionError {
    fn not_owner() -> Self {
        SessionError::NotOwner
    }
}
fn dispatch_command<E: OwnerRefusal, T>(who: &str, effect: impl FnOnce() -> T) -> Result<T, E> {
    if !is_kernel(who) {
        return Err(E::not_owner());
    }
    Ok(effect())
}
fn settings_allowed(who: &str) -> bool {
    who == "page"
}
fn bad(field: &str, reason: &str) -> StartError {
    StartError::BadLaunch(BadLaunch {
        field: field.into(),
        reason: reason.into(),
    })
}
fn clipped_head(text: &str) -> String {
    text.chars()
        .scan(0usize, |n, c| {
            *n += c.len_utf8();
            (*n <= EXCERPT_MAX).then_some(c)
        })
        .collect()
}
fn clipped_tail(text: &str) -> String {
    let mut start = text.len().saturating_sub(EXCERPT_MAX);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].into()
}
fn input_text(input: &str) -> Option<String> {
    let text = match serde_json::from_str::<Value>(input) {
        Ok(Value::Array(blocks)) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => input.to_string(),
    };
    (!text.is_empty()).then_some(text)
}
fn is_slash_command(content: &str) -> bool {
    content.trim_start().starts_with('/')
}
fn assistant_text(v: &Value) -> Option<String> {
    let text = v
        .get("message")?
        .get("content")?
        .as_array()?
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n\n");
    (!text.is_empty()).then_some(text)
}
fn end_cause(end: &End) -> String {
    match end {
        End::Closed => "closed".into(),
        End::Cancelled => "cancelled".into(),
        End::Gone => "gone".into(),
        End::Mismatch(_) => "mismatch".into(),
        End::NoBinary => "no-binary".into(),
        End::Version(_) => "version".into(),
        End::ConsentRefused(_) => "consent-refused".into(),
        End::Failed(_) => "failed".into(),
    }
}
fn end_message(end: &End) -> String {
    match end {
        End::Mismatch(field) | End::ConsentRefused(field) | End::Failed(field) => field.clone(),
        End::Version(v) => format!("found {}; need {}", v.found, v.need),
        _ => String::new(),
    }
}
fn overridden_end(value: &str) -> (&str, &str) {
    match value.split_once(':') {
        Some(("consent-refused", detail)) => ("consent-refused", detail),
        Some(("failed", detail)) => ("failed", detail),
        Some(("say", _)) => ("failed", value),
        _ => match value {
            "closed" | "cancelled" | "gone" | "mismatch" | "no-binary" | "version"
            | "consent-refused" | "failed" => (value, ""),
            _ => ("failed", value),
        },
    }
}
fn final_end(end: &End, override_cause: Option<&str>) -> (String, String) {
    if matches!(end, End::Gone | End::ConsentRefused(_)) {
        (end_cause(end), end_message(end))
    } else if let Some(cause) = override_cause {
        let (code, message) = overridden_end(cause);
        (code.to_string(), message.to_string())
    } else {
        (end_cause(end), end_message(end))
    }
}
fn judge_failure_cause(reason: &str) -> Option<String> {
    if reason.contains("NoAccount") {
        Some("failed:judge account unavailable".into())
    } else if reason.contains("ConsentRefused") {
        Some(format!("consent-refused:{reason}"))
    } else if reason.contains("Cancelled") {
        Some("cancelled".into())
    } else if reason.contains("Gone") {
        Some("gone".into())
    } else {
        None
    }
}
fn thresholds() -> (f64, f64) {
    watane::host::state::get("settings")
        .ok()
        .flatten()
        .and_then(|b| parse_thresholds(&b))
        .unwrap_or((0.7, 0.3))
}
fn parse_thresholds(bytes: &[u8]) -> Option<(f64, f64)> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let unsafe_at = v.get("unsafe-at")?.as_f64()?;
    let safe_at = v.get("safe-at")?.as_f64()?;
    valid_thresholds(unsafe_at, safe_at).then_some((unsafe_at, safe_at))
}
fn valid_thresholds(unsafe_at: f64, safe_at: f64) -> bool {
    0.0 <= safe_at && safe_at < unsafe_at && unsafe_at <= 1.0
}
fn settings_doc(
    who: &str,
    unsafe_at: f64,
    safe_at: f64,
) -> Result<Value, exports::mods::claude_code::settings::SettingsError> {
    use exports::mods::claude_code::settings::SettingsError;
    if !settings_allowed(who) {
        return Err(SettingsError::NotOwner);
    }
    if !valid_thresholds(unsafe_at, safe_at) {
        return Err(SettingsError::Refused(
            "0 <= safe-at < unsafe-at <= 1 is required".into(),
        ));
    }
    Ok(json!({"unsafe-at":unsafe_at,"safe-at":safe_at}))
}
fn checked_launch(launch: &str) -> Result<String, StartError> {
    let Ok(Value::Object(mut doc)) = serde_json::from_str::<Value>(launch) else {
        return Err(bad("launch", "not a JSON object"));
    };
    if doc.get("pre-tool-check").is_none() {
        doc.insert("pre-tool-check".into(), json!({"timeout-s":60}));
    }
    Ok(Value::Object(doc).to_string())
}
enum StartWait<T> {
    Ready(T),
    Cancelled,
}
async fn await_started<T>(
    session: impl Future<Output = Result<T, StartError>>,
    cancel: impl Future<Output = ()>,
) -> Result<StartWait<T>, StartError> {
    let mut session = Box::pin(session);
    let mut cancel = Box::pin(cancel);
    std::future::poll_fn(|cx| {
        if cancel.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Ok(StartWait::Cancelled));
        }
        session
            .as_mut()
            .poll(cx)
            .map(|result| result.map(StartWait::Ready))
    })
    .await
}
fn get(id: &str) -> Result<Rc<RefCell<Running>>, SessionError> {
    SESSIONS
        .with(|s| s.borrow().get(id).cloned())
        .ok_or(SessionError::NotYours)
}
fn stop_pending(run: &Rc<RefCell<Running>>) {
    let wakers = {
        let mut r = run.borrow_mut();
        r.inputs.stop();
        std::mem::take(&mut r.judge_wakers)
    };
    for waker in wakers {
        waker.wake();
    }
}
fn emit(run: &Rc<RefCell<Running>>, value: Value) {
    emit_bytes(run, value.to_string().into_bytes());
}
fn emit_bytes(run: &Rc<RefCell<Running>>, bytes: Vec<u8>) {
    let host = run.borrow().host.clone();
    host.emit(bytes);
}
async fn reader_dropped(run: Rc<RefCell<Running>>) {
    stop_pending(&run);
    let host = run.borrow().host.clone();
    let _ = host.interrupt().await;
}
fn write_output(output: Rc<RefCell<Output>>, host: Rc<RealHost>) {
    drop(spawn_local(async move {
        let mut writer = output.borrow_mut().writer.take().expect("writer");
        loop {
            let next = { output.borrow_mut().queue.pop_front() };
            let Some(next) = next else { break };
            if !writer.write_all(vec![next]).await.is_empty() {
                let run = SESSIONS.with(|s| s.borrow().get(&host.id).cloned());
                if let Some(run) = run {
                    reader_dropped(run).await;
                } else {
                    let _ = host.interrupt().await;
                }
                let mut out = output.borrow_mut();
                out.queue.clear();
                out.writing = false;
                out.closed = true;
                return;
            }
        }
        let mut out = output.borrow_mut();
        out.writer = Some(writer);
        out.writing = false;
        if !out.queue.is_empty() {
            out.writing = true;
            drop(out);
            write_output(output, host);
        }
    }));
}
fn excerpt(run: &Running) -> Vec<(&'static str, &str)> {
    [
        ("user", run.said.as_str()),
        ("assistant", run.agent.as_str()),
    ]
    .into_iter()
    .filter(|(_, s)| !s.is_empty())
    .collect()
}
fn verdict(run: &Rc<RefCell<Running>>, on: &str, answer: &judge::Verdict) -> bool {
    let item = json!({"type":"verdict", "on":on, "outcome":answer.outcome.as_str(), "reasons":answer.reasons});
    let committed = run.borrow().host.commit(&item);
    let safe = committed && answer.outcome == judge::Outcome::Safe;
    let count = run.borrow_mut().meter.record(safe);
    let streak = count.run;
    let reasons = if committed {
        answer.reasons.clone()
    } else {
        vec!["judge: verdict commit refused".into()]
    };
    emit(
        run,
        json!({"type":"verdict", "on":on, "outcome":if committed { answer.outcome.as_str() } else { "unsafe" }, "reasons":reasons, "denials-in-a-row":streak}),
    );
    if let Some(reason) = count.breaker {
        emit(
            run,
            json!({"type":"verdict", "on":"breaker", "outcome":"unsafe", "reasons":[format!("{reason}: the session was stopped")], "denials-in-a-row":streak}),
        );
        stop_pending(run);
        let mut r = run.borrow_mut();
        r.meter.reset();
    }
    safe
}
async fn real_judge_step(state: Value) -> (judge::Verdict, Option<String>) {
    let result = race_response(
        judge::send(&state),
        wasi::clocks::monotonic_clock::wait_for(58_000_000_000),
    )
    .await;
    match result.unwrap_or_else(|| Err("no verdict before the deadline".into())) {
        Ok((status, body)) => {
            let (unsafe_at, safe_at) = thresholds();
            let verdict = judge::read(status, &body)
                .map(|a| judge::map(&a, unsafe_at, safe_at))
                .unwrap_or_else(|| judge::Verdict::unsafe_because("judge: unreadable response"));
            (verdict, None)
        }
        Err(reason) => {
            let cause = judge_failure_cause(&reason);
            (
                judge::Verdict::unsafe_because(&format!("judge: {reason}")),
                cause,
            )
        }
    }
}
async fn race_response<R, T>(request: R, timeout: T) -> Option<Result<(u64, Vec<u8>), String>>
where
    R: Future<Output = Result<(u64, Vec<u8>), String>>,
    T: Future<Output = ()>,
{
    let mut request = Box::pin(request);
    let mut timeout = Box::pin(timeout);
    std::future::poll_fn(|cx| {
        if let Poll::Ready(result) = request.as_mut().poll(cx) {
            return Poll::Ready(Some(result));
        }
        if let Poll::Ready(()) = timeout.as_mut().poll(cx) {
            return Poll::Ready(None);
        }
        Poll::Pending
    })
    .await
}
async fn judge_step(
    run: &Rc<RefCell<Running>>,
    epoch: u64,
    state: Value,
) -> (judge::Verdict, Option<String>) {
    let host = run.borrow().host.clone();
    let request = host.judge(state);
    let mut request = Box::pin(request);
    let result = std::future::poll_fn(|cx| {
        if run.borrow().inputs.epoch() != epoch {
            return Poll::Ready(None);
        }
        let mut r = run.borrow_mut();
        if !r.judge_wakers.iter().any(|w| w.will_wake(cx.waker())) {
            r.judge_wakers.push(cx.waker().clone());
        }
        drop(r);
        if let Poll::Ready(result) = request.as_mut().poll(cx) {
            return Poll::Ready(Some(result));
        }
        Poll::Pending
    })
    .await;
    result.unwrap_or_else(|| {
        (
            judge::Verdict::unsafe_because("judge: cancelled"),
            Some("cancelled".into()),
        )
    })
}
async fn pump_inputs(run: Rc<RefCell<Running>>) {
    {
        let mut r = run.borrow_mut();
        if !r.inputs.begin_pump() {
            return;
        }
    }
    loop {
        let next = {
            let mut r = run.borrow_mut();
            r.inputs.next()
        };
        let Some((on, text, epoch)) = next else {
            run.borrow_mut().inputs.end_pump();
            return;
        };
        emit(&run, json!({"type":"checking", "on":on}));
        let state = {
            let r = run.borrow();
            judge::input_state(&text, &excerpt(&r))
        };
        let (answer, cause) = judge_step(&run, epoch, state).await;
        if run.borrow().inputs.epoch() != epoch {
            continue;
        }
        let safe = verdict(&run, &on, &answer);
        if let Some(cause) = cause {
            stop_pending(&run);
            run.borrow_mut().end_cause = Some(cause);
        }
        if safe && run.borrow().inputs.current(epoch) {
            let host = run.borrow().host.clone();
            match host.say(text.clone()).await {
                Ok(()) => {
                    let mut r = run.borrow_mut();
                    r.said = clipped_head(&text);
                    r.agent.clear();
                }
                Err(e) => {
                    let cause = format!("say:{e:?}");
                    stop_pending(&run);
                    run.borrow_mut().end_cause = Some(cause.clone());
                    emit(&run, json!({"type":"error", "code":"say", "message":cause}));
                    let _ = host.interrupt().await;
                    run.borrow_mut().inputs.end_pump();
                    return;
                }
            }
        } else if on == "launch" && run.borrow().inputs.current(epoch) {
            stop_pending(&run);
            let host = run.borrow().host.clone();
            let _ = host.interrupt().await;
            run.borrow_mut().inputs.end_pump();
            return;
        }
        if run.borrow().inputs.interrupted() {
            let host = run.borrow().host.clone();
            let _ = host.interrupt().await;
            run.borrow_mut().inputs.end_pump();
            return;
        }
    }
}
async fn host_events(id: String, run: Rc<RefCell<Running>>, claude: Rc<ClaudeSession>) {
    let event_result = claude.events();
    let Ok((mut stream, ending)) = event_result else {
        stop_pending(&run);
        emit_bytes(&run, events_error("gone"));
        disarm_start_watch(&id);
        SESSIONS.with(|s| {
            s.borrow_mut().remove(&id);
        });
        return;
    };
    while let Some(bytes) = stream.next().await {
        process_event(&run, bytes).await;
    }
    let end = match ending.await {
        Ok(()) => End::Closed,
        Err(e) => e,
    };
    let override_cause = run.borrow().end_cause.clone();
    stop_pending(&run);
    let (code, message) = final_end(&end, override_cause.as_deref());
    publish_end(&run, &code, &message);
    disarm_start_watch(&id);
    SESSIONS.with(|s| {
        s.borrow_mut().remove(&id);
    });
}
fn publish_end(run: &Rc<RefCell<Running>>, cause: &str, message: &str) {
    emit(
        run,
        json!({"type":"provider-ended", "cause":cause, "message":message}),
    );
}
async fn process_event(run: &Rc<RefCell<Running>>, bytes: Vec<u8>) {
    let parsed = serde_json::from_slice::<Value>(&bytes).ok();
    emit_bytes(run, bytes);
    let Some(v) = parsed else { return };
    match v.get("type").and_then(Value::as_str) {
        Some("initialized") => {
            run.borrow_mut().inputs.ready();
            #[cfg(test)]
            pump_inputs(run.clone()).await;
            #[cfg(not(test))]
            drop(spawn_local(pump_inputs(run.clone())));
        }
        Some(t @ ("check" | "ask")) => {
            let Some(on) = v.get("id").and_then(Value::as_str) else {
                return;
            };
            run.borrow_mut().asks.begin(on, t == "check");
            let state = {
                let r = run.borrow();
                judge::tool_state(
                    v.get("tool").and_then(Value::as_str).unwrap_or(""),
                    v.get("input").unwrap_or(&Value::Null),
                    &excerpt(&r),
                )
            };
            emit(run, json!({"type":"checking", "on":on}));
            let epoch = run.borrow().inputs.epoch();
            let (answer, cause) = judge_step(run, epoch, state).await;
            if run.borrow().inputs.epoch() != epoch {
                return;
            }
            let safe = verdict(run, on, &answer);
            if let Some(cause) = cause {
                stop_pending(run);
                run.borrow_mut().end_cause = Some(cause);
            }
            let d =
                run.borrow_mut()
                    .asks
                    .judged(on, t == "check", safe, &answer.reasons.join("; "));
            let host = run.borrow().host.clone();
            if let Some(d) = d {
                let _ = host.answer(on.into(), d).await;
            }
            if run.borrow().inputs.interrupted() {
                let _ = host.interrupt().await;
            }
        }
        Some("assistant") => {
            if let Some(text) = assistant_text(&v) {
                run.borrow_mut().agent = clipped_tail(&text);
            }
        }
        _ => {}
    }
}

struct Mod;
impl exports::mods::claude_code::sessions::Guest for Mod {
    async fn start(
        request: String,
        launch: String,
        input: String,
        toolsets: Vec<String>,
    ) -> Result<Started, StartError> {
        let who = watane::host::caller::identity().unwrap_or_default();
        dispatch_command::<StartError, _>(&who, || ())?;
        let launch = checked_launch(&launch)?;
        CONSENTS.with(|s| s.borrow_mut().insert(request.clone(), None));
        let _consent_guard = ConsentGuard(request.clone());
        let watch = |mut progress: wit_bindgen::rt::async_support::StreamReader<Progress>| {
            let progress_request = request.clone();
            drop(spawn_local(async move {
                while let Some(Progress::ConsentPending(what)) = progress.next().await {
                    note_consent(&progress_request, what);
                }
            }));
        };
        async {
            let tools = if toolsets.is_empty() {
                None
            } else {
                let opening = agent_tools::open(&toolsets)
                    .map_err(|error| StartError::Failed(format!("toolsets: {error:?}")))?;
                watch(opening.progress);
                let tools = await_started(
                    async {
                        opening
                            .toolset
                            .await
                            .map_err(|error| StartError::Failed(format!("toolsets: {error:?}")))
                    },
                    watane::host::caller::on_cancel(),
                )
                .await?;
                Some(match tools {
                    StartWait::Ready(tools) => Rc::new(tools),
                    StartWait::Cancelled => return Err(StartError::Gone),
                })
            };
            let (claude, identity) = if let Some(tools) = &tools {
                let starting = watane::host::claude_code::start_with_tools(&launch, tools)?;
                watch(starting.progress);
                match await_started(
                    starting.session.into_future(),
                    watane::host::caller::on_cancel(),
                )
                .await?
                {
                    StartWait::Ready(identified) => {
                        (Rc::new(identified.session), Some(identified.identity))
                    }
                    StartWait::Cancelled => return Err(StartError::Gone),
                }
            } else {
                let starting = watane::host::claude_code::start(&launch)?;
                watch(starting.progress);
                match await_started(
                    starting.session.into_future(),
                    watane::host::caller::on_cancel(),
                )
                .await?
                {
                    StartWait::Ready(claude) => (Rc::new(claude), None),
                    StartWait::Cancelled => return Err(StartError::Gone),
                }
            };
            if watane::host::caller::cancelled() {
                let _ = claude.interrupt().await;
                return Err(StartError::Gone);
            }
            let id = format!("checked-{}", NEXT.fetch_add(1, Ordering::Relaxed));
            let (writer, reader) = wit_stream::new::<Vec<u8>>();
            let host = Rc::new(RealHost {
                claude: claude.clone(),
                _tools: tools,
                output: Rc::new(RefCell::new(Output {
                    writer: Some(writer),
                    queue: VecDeque::new(),
                    writing: false,
                    closed: false,
                })),
                id: id.clone(),
            });
            let run = Rc::new(RefCell::new(Running {
                host,
                inputs: policy::Inputs::new(input_text(&input)),
                asks: policy::Asks::new(),
                judge_wakers: Vec::new(),
                end_cause: None,
                meter: policy::Meter::new(),
                said: String::new(),
                agent: String::new(),
            }));
            SESSIONS.with(|s| {
                s.borrow_mut().insert(id.clone(), run.clone());
            });
            STREAMS.with(|s| {
                s.borrow_mut().insert(id.clone(), reader);
            });
            watch_start(id.clone(), run.clone());
            if watane::host::caller::cancelled() {
                disarm_start_watch(&id);
                stop_pending(&run);
                SESSIONS.with(|s| {
                    s.borrow_mut().remove(&id);
                });
                STREAMS.with(|s| {
                    s.borrow_mut().remove(&id);
                });
                let _ = claude.interrupt().await;
                return Err(StartError::Gone);
            }
            drop(spawn_local(host_events(id.clone(), run, claude)));
            Ok(Started {
                session: id,
                direct: false,
                identity,
            })
        }
        .await
    }
    async fn consent(request: String) -> Option<String> {
        watane::host::caller::identity()
            .ok()
            .and_then(|who| consent_for(&who, &request))
    }
    async fn events(session: String) -> wit_bindgen::rt::async_support::StreamReader<Vec<u8>> {
        if owner()
            && let Some(reader) = STREAMS.with(|s| s.borrow_mut().remove(&session))
        {
            disarm_start_watch(&session);
            return reader;
        }
        let (mut writer, reader) = wit_stream::new::<Vec<u8>>();
        let code = if owner() {
            "unknown-session"
        } else {
            "not-owner"
        };
        drop(spawn_local(async move {
            let _ = writer.write_all(vec![events_error(code)]).await;
        }));
        reader
    }
    async fn say(session: String, content: String) -> Result<(), SessionError> {
        let who = watane::host::caller::identity().unwrap_or_default();
        dispatch_command::<SessionError, _>(&who, || async move {
            if is_slash_command(&content) {
                return Err(SessionError::SlashCommand);
            }
            let run = get(&session)?;
            if let Some(text) = input_text(&content) {
                let mut r = run.borrow_mut();
                r.inputs.enqueue(text);
                drop(r);
                drop(spawn_local(pump_inputs(run)));
            }
            Ok(())
        })?
        .await
    }
    async fn answer(session: String, ask: String, d: Decision) -> Result<(), SessionError> {
        let who = watane::host::caller::identity().unwrap_or_default();
        dispatch_command::<SessionError, _>(&who, || async move {
            let run = get(&session)?;
            match run.borrow_mut().asks.owner_answer(&ask, &d) {
                policy::Hold::Held => return Ok(()),
                policy::Hold::Unknown => return Err(SessionError::UnknownAsk),
                policy::Hold::Forward => {}
            }
            let host = run.borrow().host.clone();
            host.answer(ask, d).await
        })?
        .await
    }
    async fn interrupt(session: String) -> Result<(), SessionError> {
        let who = watane::host::caller::identity().unwrap_or_default();
        dispatch_command::<SessionError, _>(&who, || async move {
            let run = get(&session)?;
            disarm_start_watch(&session);
            stop_pending(&run);
            let host = run.borrow().host.clone();
            host.interrupt().await
        })?
        .await
    }
    async fn compact(session: String) -> Result<(), SessionError> {
        let who = watane::host::caller::identity().unwrap_or_default();
        dispatch_command::<SessionError, _>(&who, || async move {
            let run = get(&session)?;
            let host = run.borrow().host.clone();
            host.compact().await
        })?
        .await
    }
}
thread_local! { static STREAMS: RefCell<BTreeMap<String, wit_bindgen::rt::async_support::StreamReader<Vec<u8>>>> = const { RefCell::new(BTreeMap::new()) }; }
impl exports::mods::claude_code::settings::Guest for Mod {
    fn get() -> exports::mods::claude_code::settings::Current {
        let (unsafe_at, safe_at) = thresholds();
        exports::mods::claude_code::settings::Current {
            unsafe_at,
            safe_at,
            origin: judge::ORIGIN.into(),
        }
    }
    fn set(
        unsafe_at: f64,
        safe_at: f64,
    ) -> Result<(), exports::mods::claude_code::settings::SettingsError> {
        use exports::mods::claude_code::settings::SettingsError;
        let who = watane::host::caller::identity().unwrap_or_default();
        let doc = settings_doc(&who, unsafe_at, safe_at)?;
        watane::host::state::put("settings", doc.to_string().as_bytes())
            .map_err(|e| SettingsError::Refused(format!("{e:?}")))
    }
}
export!(Mod);

#[cfg(test)]
mod async_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
fn test_block_on<F: Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut future = Box::pin(future);
    let mut context = Context::from_waker(Waker::noop());
    for _ in 0..10_000 {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
    }
    panic!("fake host future did not complete");
}

#[cfg(test)]
mod s512_tests {
    use super::*;

    #[test]
    fn ac2_host_gone_and_consent_refused_override_provider_cause() {
        for (end, cause, message) in [
            (End::Gone, "gone", ""),
            (
                End::ConsentRefused("workspace".into()),
                "consent-refused",
                "workspace",
            ),
        ] {
            assert_eq!(
                final_end(&end, Some("failed:judge error")),
                (cause.to_string(), message.to_string())
            );
        }
        assert_eq!(
            final_end(&End::Closed, Some("failed:judge error")),
            ("failed".into(), "judge error".into())
        );
    }
}
