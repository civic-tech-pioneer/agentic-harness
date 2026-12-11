//! The glue: the crate's `Host` and `State` over host 19's imports, and the exports (AC4-AC6).
//! Each call builds a `Kernel` over the imports, runs the one crate call, and maps the result.

use crate::exports::mods::agent::{manage, sessions};
use crate::exports::watane::host::{stream_producer, stream_sink, timer_sink};
use crate::map;
use crate::mods::claude_code::sessions as provider;
use crate::watane::host::{
    agent_tools, caller, claude_session, host_info, https_stream, refusal, state, streams, timers,
};
use agent_kernel::call::{self, CallKernel};
use agent_kernel::state::{StateError, TryState};
use agent_kernel::{
    Attached, Host, KernelError, Outcome, Request, Started, State, StreamError, TooLarge, Tool,
    MAX_VALUE,
};
use serde_json::Value;

struct Export;

crate::export!(Export with_types_in crate);

/// `watane:host/state`.
#[derive(Default)]
struct WitState {
    first_error: Option<StateError>,
}

fn refusal_name(code: refusal::Code) -> &'static str {
    use refusal::Code as C;
    match code {
        C::BadRequest => "bad-request",
        C::NoMod => "no-mod",
        C::NoFunction => "no-function",
        C::Disabled => "disabled",
        C::NotGranted => "not-granted",
        C::Conflict => "conflict",
        C::Cancelled => "cancelled",
        C::Trap => "trap",
        C::Internal => "internal",
        C::LimitMemory => "limit-memory",
        C::LimitHandles => "limit-handles",
        C::LimitInbound => "limit-inbound",
        C::LimitDepth => "limit-depth",
        C::LimitStateSize => "limit-state-size",
        C::LimitStateQuota => "limit-state-quota",
        C::LimitCallBuffer => "limit-call-buffer",
        C::LimitToolCalls => "limit-tool-calls",
    }
}

fn state_error(error: state::StateError) -> StateError {
    match error {
        state::StateError::Conflict => StateError::Conflict,
        state::StateError::Refused(code) => StateError::Refused(refusal_name(code).into()),
    }
}

impl WitState {
    fn latch(&mut self, error: StateError) -> StateError {
        if self.first_error.is_none() {
            self.first_error = Some(error.clone());
        }
        error
    }
}

impl State for WitState {
    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.try_get(key).ok().flatten()
    }
    fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
        if value.len() > MAX_VALUE {
            return Err(TooLarge(MAX_VALUE));
        }
        if let Err(error) = self.try_put(key, value) {
            if let StateError::TooLarge(limit) = error {
                return Err(TooLarge(limit));
            }
        }
        Ok(())
    }
    fn delete(&mut self, key: &str) {
        let _ = self.try_delete(key);
    }
}

impl TryState for WitState {
    fn check(&self) -> Result<(), StateError> {
        self.first_error.clone().map_or(Ok(()), Err)
    }
    fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError> {
        self.check()?;
        state::get(key).map_err(|error| self.latch(state_error(error)))
    }
    fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
        self.check()?;
        if value.len() > MAX_VALUE {
            return Err(StateError::TooLarge(MAX_VALUE));
        }
        state::put(key, &value).map_err(|error| self.latch(state_error(error)))
    }
    fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
        self.check()?;
        state::delete(key).map_err(|error| self.latch(state_error(error)))
    }
    fn try_commit(&mut self) -> Result<(), StateError> {
        self.check()?;
        state::commit().map_err(|error| self.latch(state_error(error)))
    }
}

/// The kernel's `Host` over `streams`, `timers`, `host-info`, the provider and `claude-session`.
/// Its `new_id` is never called: `call::run` keeps the counter in the call's buffer.
struct WitHost;

impl Host for WitHost {
    fn generation(&mut self) -> u64 {
        host_info::generation()
    }
    fn now(&mut self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
    fn new_id(&mut self) -> String {
        unreachable!("call::run counts ids")
    }
    fn timer_after(&mut self, id: &str, delay_ms: u64) {
        let _ = timers::after(id, delay_ms);
    }
    fn timer_cancel(&mut self, id: &str) {
        timers::cancel(id);
    }
    fn timer_firing_origin(&mut self) -> Option<String> {
        timers::firing_origin()
    }
    /// `caller.connection()` (2.1, watane F-P2): the page's connection, else `none`.
    fn connection(&mut self) -> Option<String> {
        caller::connection()
    }
    /// `agent-access.ask` (2.1): a request, applied after the call commits.
    fn access_ask(
        &mut self,
        q: agent_kernel::manage::AccessQuestion,
    ) -> Result<String, agent_kernel::manage::AccessError> {
        use crate::watane::host::agent_access as a;
        use agent_kernel::manage::{AccessError as E, AccessQuestion as Q};
        let q = match q {
            Q::Manage => a::Question::Manage,
            Q::Allow {
                client,
                profile,
                reach,
            } => a::Question::Allow((client, profile, reach)),
            Q::Store { profile, text } => a::Question::Store((profile, text)),
            Q::Remove { profile } => a::Question::Remove(profile),
        };
        a::ask(&q).map_err(|e| match e {
            a::AccessError::NotPage => E::NotPage,
            a::AccessError::NoMod => E::NoMod,
            a::AccessError::TooLarge => E::TooLarge,
            a::AccessError::TooMany => E::TooMany,
        })
    }
    /// The `offers` collect (2.3, W34), in the order the host returns the answers.
    fn offers_profiles(&mut self) -> Vec<agent_kernel::manage::OfferedProfile> {
        crate::mods::agent::offers::profiles()
            .into_iter()
            .map(|o| agent_kernel::manage::OfferedProfile {
                name: o.name,
                description: o.description,
                profile: o.profile,
            })
            .collect()
    }
    /// A direct stream takes the request on `claude-session`, a `direct: false` one on the
    /// provider; a `session-error` is ignored, the turn's end comes on the stream (2.1).
    fn request(&mut self, r: Request) {
        match r {
            Request::Turn {
                stream,
                direct,
                input,
                ..
            } => {
                let text = agent_kernel::input_text(&input);
                let _ = if direct {
                    claude_session::say(&stream, &text)
                } else {
                    provider::say(&stream, &text)
                };
            }
            Request::Interrupt { stream, direct, .. } => {
                let _ = if direct {
                    claude_session::interrupt(&stream)
                } else {
                    provider::interrupt(&stream)
                };
            }
            Request::Answer {
                stream,
                direct,
                ask,
                decision,
                ..
            } => {
                let d = map::decision(&decision);
                let _ = if direct {
                    claude_session::answer(&stream, &ask, &d)
                } else {
                    provider::answer(&stream, &ask, &d)
                };
            }
            Request::Cancel { stream, .. } => {
                if !stream.is_empty() {
                    streams::cancel(&stream);
                }
            }
        }
    }
    fn open_stream(&mut self) -> Result<String, StreamError> {
        streams::open().map_err(map::stream_error)
    }
    fn start_provider(&mut self, launch: &str, input: &str) -> Result<Started, String> {
        provider::start(launch, input)
            .map(|s| Started {
                stream: s.stream,
                direct: s.direct,
            })
            .map_err(map::start_error)
    }
    fn cancel_stream(&mut self, stream: &str) {
        streams::cancel(stream);
    }
    fn push(&mut self, stream: &str, value: Value) -> Result<(), StreamError> {
        let bytes = serde_json::to_vec(&value).map_err(|_| StreamError::TooLarge)?;
        streams::push(stream, &bytes).map_err(map::stream_error)
    }
    fn close_stream(&mut self, stream: &str, outcome: Outcome) {
        streams::close(stream, &map::outcome(outcome));
    }
    fn resume_stream(&mut self, stream: &str) {
        let _ = streams::resume(stream);
    }
    /// `https-stream.start`: an `Err` is the `start-error` as `map::start_error` names it.
    fn https_start(&mut self, request: &str) -> Result<String, String> {
        https_stream::start(request).map_err(map::start_error)
    }
    fn tools_open(&mut self, toolsets: &[String]) -> Result<String, String> {
        agent_tools::open(toolsets).map_err(map::tools_error)
    }
    fn tools_describe(&mut self, handle: &str) -> Result<Vec<Tool>, String> {
        agent_tools::describe(handle)
            .map(|v| {
                v.into_iter()
                    .map(|t| Tool {
                        name: t.name,
                        description: t.description,
                        input_schema: t.input_schema,
                        parallel: t.parallel,
                        idempotent: t.idempotent,
                    })
                    .collect()
            })
            .map_err(map::tools_error)
    }
    fn tools_call(
        &mut self,
        handle: &str,
        key: &str,
        tool: &str,
        args: &str,
    ) -> Result<String, String> {
        agent_tools::call(handle, key, tool, args).map_err(map::tools_error)
    }
    fn tools_close(&mut self, handle: &str) {
        agent_tools::close(handle)
    }
}

/// Runs one crate call (S32 R1, `call::run`): `Ok` commits its writes, `Err` drops them.
fn run<T>(
    f: impl FnOnce(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
) -> Result<T, KernelError> {
    call::run(WitState::default(), WitHost, f).0
}

/// 2.3: the owner is `caller.identity()`, never `who()`.
fn me() -> String {
    caller::identity()
}

fn run_client<T>(
    f: impl FnOnce(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
) -> Result<T, KernelError> {
    run_client_with_page_origin(|k| {
        let value = f(k)?;
        k.drain_owed();
        Ok(value)
    })
}

fn run_client_with_page_origin<T>(
    f: impl FnOnce(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
) -> Result<T, KernelError> {
    run(|k| {
        let value = f(k)?;
        if me() == "page" {
            k.arm_page_origin();
        }
        Ok(value)
    })
}

impl sessions::Guest for Export {
    fn start(
        key: String,
        profile: String,
        overlay: String,
        input: String,
    ) -> Result<String, sessions::Error> {
        run_client(|k| k.start(&me(), &key, &profile, &overlay, &input))
            .map(|c| c.value)
            .map_err(map::error)
    }
    fn start_in_folder(
        key: String,
        profile: String,
        overlay: String,
        input: String,
        folder: String,
    ) -> Result<String, sessions::Error> {
        run_client(|k| k.start_in_folder(&me(), &key, &profile, &overlay, &input, &folder))
            .map(|c| c.value)
            .map_err(map::error)
    }

    /// 9.1, 9.2: by profile name, as `start` would check it.
    fn check(profile: String, overlay: String) -> Vec<sessions::Refusal> {
        run_client(|k| Ok(k.check_named(&me(), &profile, &overlay)))
            .unwrap_or_default()
            .into_iter()
            .map(map::refusal)
            .collect()
    }
    fn profiles() -> Vec<sessions::ProfileInfo> {
        run_client(|k| Ok(k.profiles(&me())))
            .unwrap_or_default()
            .into_iter()
            .map(|p| sessions::ProfileInfo {
                name: p.name,
                backend: p.backend,
                model: p.model,
            })
            .collect()
    }
    /// `caps` is not used in stage A: the crate's `attach` takes no capabilities.
    fn attach(
        session: String,
        after: u64,
        _caps: String,
    ) -> Result<streams::StreamId, sessions::Error> {
        match run_client(|k| k.attach(&me(), &session, after)) {
            Ok(c) => match c.value {
                Attached::Live { stream } => Ok(stream),
                Attached::Behind { through } => Err(sessions::Error::Behind(through)),
            },
            Err(e) => Err(map::error(e)),
        }
    }
    fn read(
        session: String,
        after: u64,
        before: Option<u64>,
        max: u32,
    ) -> Result<sessions::Page, sessions::Error> {
        run_client(|k| k.read(&me(), &session, after, before, max))
            .map(|p| sessions::Page {
                entries: p.entries,
                last: p.last,
            })
            .map_err(map::error)
    }
    fn say(session: String, key: String, input: String) -> Result<u64, sessions::Error> {
        run_client(|k| k.say(&me(), &session, &key, &input))
            .map(|c| c.value)
            .map_err(map::error)
    }
    fn answer(
        session: String,
        key: String,
        ask: String,
        decision: String,
    ) -> Result<(), sessions::Error> {
        run_client(|k| k.answer(&me(), &session, &key, &ask, &decision))
            .map(|_| ())
            .map_err(map::error)
    }
    fn interrupt(session: String, replacement: Option<String>) -> Result<(), sessions::Error> {
        run_client(|k| k.interrupt(&me(), &session, replacement.as_deref()))
            .map(|_| ())
            .map_err(map::error)
    }
    fn cancel(session: String) {
        let _ = run_client(|k| k.cancel(&me(), &session));
    }
    fn list(
        after: Option<String>,
        max: u32,
    ) -> Result<Vec<sessions::SessionInfo>, sessions::Error> {
        run_client(|k| k.list(&me(), after.as_deref(), max))
            .map(|v| {
                v.into_iter()
                    .map(|i| sessions::SessionInfo {
                        id: i.id,
                        title: i.title,
                        profile: i.profile,
                        backend: i.backend,
                        workspace: i.workspace,
                        turn: i.turn,
                        updated: i.updated,
                    })
                    .collect()
            })
            .map_err(map::error)
    }
    fn rename(session: String, title: String) -> Result<(), sessions::Error> {
        run_client(|k| k.rename(&me(), &session, &title)).map_err(map::error)
    }
    fn delete(session: String) -> Result<(), sessions::Error> {
        run_client(|k| k.delete(&me(), &session)).map_err(map::error)
    }
    fn queued(session: String) -> Result<Vec<sessions::QueuedInput>, sessions::Error> {
        run_client(|k| k.queued(&me(), &session))
            .map(|v| {
                v.into_iter()
                    .map(|q| sessions::QueuedInput {
                        n: q.n,
                        input: q.input,
                    })
                    .collect()
            })
            .map_err(map::error)
    }
    fn unqueue(session: String, n: u64) -> Result<(), sessions::Error> {
        run_client(|k| k.unqueue(&me(), &session, n))
            .map(|_| ())
            .map_err(map::error)
    }
    fn take_back(session: String, allow: String) -> Result<(), sessions::Error> {
        run_client(|k| k.take_back(&me(), &session, &allow))
            .map(|_| ())
            .map_err(map::error)
    }
}

/// 2.3 `manage`: each function is the crate's, with `caller.identity()` as the caller (9.10).
impl manage::Guest for Export {
    fn open() -> Result<String, sessions::Error> {
        run(|k| k.manage_open(&me())).map_err(map::error)
    }
    fn close() -> Result<(), sessions::Error> {
        run(|k| k.manage_close(&me())).map_err(map::error)
    }
    fn profiles(
        after: Option<String>,
        max: u32,
    ) -> Result<Vec<manage::StoredProfile>, sessions::Error> {
        run(|k| k.manage_profiles(&me(), after.as_deref(), max))
            .map(|v| v.into_iter().map(map::stored_profile).collect())
            .map_err(map::error)
    }
    fn profile(name: String) -> Result<String, sessions::Error> {
        run(|k| k.manage_profile(&me(), &name)).map_err(map::error)
    }
    fn put_profile(name: String, profile: String) -> Result<String, sessions::Error> {
        run(|k| k.manage_put_profile(&me(), &name, &profile)).map_err(map::error)
    }
    fn delete_profile(name: String) -> Result<(), sessions::Error> {
        run(|k| k.manage_delete_profile(&me(), &name)).map_err(map::error)
    }
    fn clients(
        after: Option<String>,
        max: u32,
    ) -> Result<Vec<manage::ClientInfo>, sessions::Error> {
        run(|k| k.manage_clients(&me(), after.as_deref(), max))
            .map(|v| v.into_iter().map(map::client_info).collect())
            .map_err(map::error)
    }
    fn forget(client: String) -> Result<(), sessions::Error> {
        run(|k| k.manage_forget(&me(), &client)).map_err(map::error)
    }
    fn allow(client: String, profile: String) -> Result<(), sessions::Error> {
        run(|k| k.manage_allow(&me(), &client, &profile)).map_err(map::error)
    }
    fn withdraw(client: String, profile: String) -> Result<u32, sessions::Error> {
        run(|k| k.manage_withdraw(&me(), &client, &profile)).map_err(map::error)
    }
    fn offers(after: u32, max: u32) -> Result<Vec<manage::OfferInfo>, sessions::Error> {
        run(|k| k.manage_offers(&me(), after, max))
            .map(|v| v.into_iter().map(map::offer_info).collect())
            .map_err(map::error)
    }
    fn offer_text(offer: String, digest: String) -> Result<String, sessions::Error> {
        run(|k| k.manage_offer_text(&me(), &offer, &digest)).map_err(map::error)
    }
    fn adopt(offer: String, digest: String, as_: String) -> Result<String, sessions::Error> {
        run(|k| k.manage_adopt(&me(), &offer, &digest, &as_)).map_err(map::error)
    }
}

/// A kernel error in a sink call fails the call: the host rolls it back (3, "Failed batch").
fn failed(call: &str, e: KernelError) -> ! {
    panic!("{call}: {e}")
}

impl stream_sink::Guest for Export {
    fn items(s: String, items: Vec<streams::Item>) -> streams::SinkOutcome {
        let batch = items.into_iter().map(|i| (i.seq, i.body)).collect();
        match run(|k| map::sink_items(k, &s, batch)) {
            Ok(o) => map::sink_outcome(o),
            Err(e) => failed("items", e),
        }
    }
    fn ended(s: String, outcome: streams::Outcome) {
        let cause = map::ended_cause(&outcome);
        if let Err(e) = run(|k| map::sink_ended(k, &s, cause)) {
            failed("ended", e);
        }
    }
}

impl stream_producer::Guest for Export {
    fn ready(s: String) {
        let _ = run(|k| Ok(k.stream_ready(&s)));
    }
    fn ended(s: String, _outcome: streams::Outcome) {
        let _ = run(|k| Ok(k.stream_ended(&s)));
    }
}

impl timer_sink::Guest for Export {
    fn fired(id: String) {
        let _ = run(|k| Ok(k.timer(&id)));
    }
}
