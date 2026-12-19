//! The glue: the crate's `Host` and `State` over host 19's imports, and the exports (AC4-AC6).
//! Each call builds a `Kernel` over the imports, runs the one crate call, and maps the result.

use crate::exports::mods::agent0_2_1::{manage, owner_reader, sessions, skill_manage};
use crate::exports::watane::host::timer_sink;
use crate::map;
use crate::mods::agent0_2_0::{offers, skill_offers};
use crate::mods::claude_code::sessions as provider;
use crate::wasi::clocks::monotonic_clock;
use crate::wasi::http::types::{Fields, Method, Request as HttpRequest, Response, Scheme};
use crate::watane::host::{
    accounts, agent_access, agent_tools, caller, host_info, reader_stream, refusal, state, timers,
};
use agent_kernel::adapters::claude::{facts, unread_init, Fact};
use agent_kernel::adapters::Kind;
use agent_kernel::call::{self, CallKernel};
use agent_kernel::openai::{tools::ToolFailure, OpenAiNext};
use agent_kernel::state::{StateError, TryState};
use agent_kernel::{
    Backend, DriveOutcome, DrivePermit, Host, KernelError, Outcome, ProviderEvent, Request,
    Started, State, Stop, StreamError, TooLarge, Tool, MAX_VALUE,
};
use futures::future::{select, AbortHandle, Abortable, Either};
use futures::pin_mut;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use wit_bindgen::rt::async_support::spawn_local;

struct Export;

thread_local! {
    static ACCESS_LEASES: RefCell<HashMap<String, AbortHandle>> = RefCell::new(HashMap::new());
    static ACTIVE_ROLES: RefCell<HashMap<String, (String, u64)>> = RefCell::new(HashMap::new());
    static ACTIVE_PAGE_DRIVES: RefCell<HashMap<String, (String, u64)>> = RefCell::new(HashMap::new());
    // The async drive owns the provider id. A concurrent Stop must address this launch's id,
    // not the Claude UUID (or a provider id from an earlier turn).
    static LIVE_CLAUDE: RefCell<HashMap<String, LiveClaude>> = RefCell::new(HashMap::new());
    static LIVE_OPENAI_TOOLS: RefCell<HashMap<String, Rc<SessionToolsEntry>>> = RefCell::new(HashMap::new());
}

/// A session's host tool resource is shared by its successive drives in this instance.
struct SessionToolsEntry {
    owner: String,
    boot: u64,
    parent: agent_tools::Toolset,
    tools: agent_tools::SessionTools,
}

#[derive(Clone)]
struct LiveClaude {
    owner: String,
    turn: u64,
    provider: String,
    stopping: bool,
    interrupted: bool,
}

fn live_claude_start(session: &str, owner: &str, turn: u64, provider: &str) {
    LIVE_CLAUDE.with(|live| {
        live.borrow_mut().insert(
            session.into(),
            LiveClaude {
                owner: owner.into(),
                turn,
                provider: provider.into(),
                stopping: false,
                interrupted: false,
            },
        );
    });
}

fn live_claude_pending(session: &str, turn: u64) -> bool {
    LIVE_CLAUDE.with(|live| {
        live.borrow()
            .get(session)
            .is_some_and(|p| p.turn == turn && p.stopping)
    })
}

fn live_claude_end(session: &str, turn: u64, provider: &str) -> bool {
    LIVE_CLAUDE.with(|live| {
        let mut live = live.borrow_mut();
        if live
            .get(session)
            .is_some_and(|p| p.turn == turn && p.provider == provider)
        {
            live.remove(session).is_some_and(|p| p.interrupted)
        } else {
            false
        }
    })
}

/// Clear the Stop fence even when the caller drops the interrupt future.
struct StopPending {
    session: String,
    provider: String,
}

impl Drop for StopPending {
    fn drop(&mut self) {
        LIVE_CLAUDE.with(|live| {
            if let Some(p) = live.borrow_mut().get_mut(&self.session) {
                if p.provider == self.provider {
                    p.stopping = false;
                }
            }
        });
    }
}

async fn claude_checkpoint(
    owner: &str,
    session: &str,
    turn: u64,
) -> Result<DrivePermit, sessions::Error> {
    // Keep the event reader (and thus the provider resource) alive while Stop writes to it.
    // A result/idle emitted in response to that write must not finish the turn before Stop's
    // own call commits idle {interrupted}.
    while live_claude_pending(session, turn) {
        role_live_beat(session)?;
        let cancelled = caller::on_cancel();
        let tick = monotonic_clock::wait_for(50_000_000);
        pin_mut!(cancelled, tick);
        if matches!(select(cancelled, tick).await, Either::Left(_)) {
            finish_drive(owner, session, turn, DriveOutcome::Interrupted);
            return Err(sessions::Error::Backend(
                "cancelled: caller dropped drive".into(),
            ));
        }
    }
    checkpoint(owner, session, turn)
}

static NEXT_ROLE_CLAIM: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Serialize, Deserialize)]
struct RoleLive {
    owner: String,
    key: String,
    session: String,
    turn: u64,
    generation: u64,
    claim: String,
    beat_ms: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct PageDriveLive {
    owner: String,
    session: String,
    turn: u64,
    generation: u64,
    claim: String,
    beat_ms: u64,
}

fn clock_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn role_live_key(session: &str) -> String {
    format!("role-live/{session}")
}
fn role_timer_id(session: &str, claim: &str) -> String {
    format!("role-watch/{session}/{claim}")
}

fn role_live_begin(
    owner: &str,
    key: &str,
    session: &str,
    turn: u64,
) -> Result<(), sessions::Error> {
    let generation = host_info::generation()
        .map_err(|e| sessions::Error::Backend(format!("generation: {e:?}")))?;
    let claim = format!(
        "{generation}-{}",
        NEXT_ROLE_CLAIM.fetch_add(1, Ordering::Relaxed)
    );
    let live = RoleLive {
        owner: owner.into(),
        key: key.into(),
        session: session.into(),
        turn,
        generation,
        claim: claim.clone(),
        beat_ms: clock_ms(),
    };
    let bytes = serde_json::to_vec(&live)
        .map_err(|e| sessions::Error::Backend(format!("role claim: {e}")))?;
    state::put(&role_live_key(session), &bytes)
        .map_err(|e| sessions::Error::Backend(format!("role claim: {e:?}")))?;
    state::commit().map_err(|e| sessions::Error::Backend(format!("role claim: {e:?}")))?;
    timers::after(&role_timer_id(session, &claim), 1_000)
        .map_err(|e| sessions::Error::Backend(format!("role timer: {e:?}")))?;
    ACTIVE_ROLES.with(|roles| {
        roles
            .borrow_mut()
            .insert(session.into(), (claim, clock_ms()));
    });
    Ok(())
}

fn role_live_beat(session: &str) -> Result<(), sessions::Error> {
    page_drive_beat(session)?;
    let active = ACTIVE_ROLES.with(|roles| roles.borrow().get(session).cloned());
    let Some((claim, last_beat)) = active else {
        return Ok(());
    };
    if clock_ms().saturating_sub(last_beat) < 500 {
        return Ok(());
    }
    // A commit also renews the host's read snapshot after another call changed state.
    state::commit().map_err(|e| sessions::Error::Backend(format!("role heartbeat: {e:?}")))?;
    let Some(bytes) = state::get(&role_live_key(session))
        .map_err(|e| sessions::Error::Backend(format!("role heartbeat: {e:?}")))?
    else {
        return Ok(());
    };
    let mut live: RoleLive = serde_json::from_slice(&bytes)
        .map_err(|e| sessions::Error::Backend(format!("role heartbeat: {e}")))?;
    if live.claim != claim {
        return Ok(());
    }
    live.beat_ms = clock_ms();
    let bytes = serde_json::to_vec(&live)
        .map_err(|e| sessions::Error::Backend(format!("role heartbeat: {e}")))?;
    state::put(&role_live_key(session), &bytes)
        .map_err(|e| sessions::Error::Backend(format!("role heartbeat: {e:?}")))?;
    state::commit().map_err(|e| sessions::Error::Backend(format!("role heartbeat: {e:?}")))?;
    ACTIVE_ROLES.with(|roles| {
        if let Some((current, last)) = roles.borrow_mut().get_mut(session) {
            if current == &claim {
                *last = live.beat_ms;
            }
        }
    });
    Ok(())
}

fn role_live_finish(session: &str) {
    let claim =
        ACTIVE_ROLES.with(|roles| roles.borrow_mut().remove(session).map(|(claim, _)| claim));
    let _ = state::delete(&role_live_key(session));
    let _ = state::commit();
    if let Some(claim) = claim {
        let _ = timers::cancel(&role_timer_id(session, &claim));
    }
}

fn role_timer_fired(id: &str) {
    let Some((session, claim)) = id
        .strip_prefix("role-watch/")
        .and_then(|part| part.split_once('/'))
    else {
        return;
    };
    if state::commit().is_err() {
        return;
    }
    let Ok(Some(bytes)) = state::get(&role_live_key(session)) else {
        return;
    };
    let Ok(live) = serde_json::from_slice::<RoleLive>(&bytes) else {
        return;
    };
    if live.session != session
        || live.claim != claim
        || host_info::generation().ok() != Some(live.generation)
    {
        return;
    }
    if clock_ms().saturating_sub(live.beat_ms) < 2_000 {
        let _ = timers::after(id, 1_000);
        return;
    }
    let failure = agent_kernel::RoleFailure::Failed("cancelled: caller dropped role turn".into());
    let _ =
        run(|k| k.role_turn_finish_step(&live.owner, &live.key, session, live.turn, Err(failure)));
    let _ = state::delete(&role_live_key(session));
    let _ = state::commit();
}

fn page_drive_key(session: &str) -> String {
    format!("page-drive/{session}")
}
fn page_drive_timer(session: &str, claim: &str) -> String {
    format!("page-drive-watch/{session}/{claim}")
}

fn page_drive_begin(owner: &str, session: &str, turn: u64) -> Result<String, sessions::Error> {
    let generation = host_info::generation()
        .map_err(|e| sessions::Error::Backend(format!("drive generation: {e:?}")))?;
    let claim = format!(
        "{generation}-{}",
        NEXT_ROLE_CLAIM.fetch_add(1, Ordering::Relaxed)
    );
    let live = PageDriveLive {
        owner: owner.into(),
        session: session.into(),
        turn,
        generation,
        claim: claim.clone(),
        beat_ms: clock_ms(),
    };
    let bytes = serde_json::to_vec(&live)
        .map_err(|e| sessions::Error::Backend(format!("drive claim: {e}")))?;
    state::put(&page_drive_key(session), &bytes)
        .map_err(|e| sessions::Error::Backend(format!("drive claim: {e:?}")))?;
    state::commit().map_err(|e| sessions::Error::Backend(format!("drive claim: {e:?}")))?;
    timers::after(&page_drive_timer(session, &claim), 1_000)
        .map_err(|e| sessions::Error::Backend(format!("drive timer: {e:?}")))?;
    ACTIVE_PAGE_DRIVES.with(|drives| {
        drives
            .borrow_mut()
            .insert(session.into(), (claim.clone(), clock_ms()));
    });
    Ok(claim)
}

fn page_drive_beat(session: &str) -> Result<(), sessions::Error> {
    let active = ACTIVE_PAGE_DRIVES.with(|drives| drives.borrow().get(session).cloned());
    let Some((claim, last_beat)) = active else {
        return Ok(());
    };
    if clock_ms().saturating_sub(last_beat) < 500 {
        return Ok(());
    }
    state::commit().map_err(|e| sessions::Error::Backend(format!("drive heartbeat: {e:?}")))?;
    let Some(bytes) = state::get(&page_drive_key(session))
        .map_err(|e| sessions::Error::Backend(format!("drive heartbeat: {e:?}")))?
    else {
        return Ok(());
    };
    let mut live: PageDriveLive = serde_json::from_slice(&bytes)
        .map_err(|e| sessions::Error::Backend(format!("drive heartbeat: {e}")))?;
    if live.claim != claim {
        return Ok(());
    }
    live.beat_ms = clock_ms();
    let bytes = serde_json::to_vec(&live)
        .map_err(|e| sessions::Error::Backend(format!("drive heartbeat: {e}")))?;
    state::put(&page_drive_key(session), &bytes)
        .map_err(|e| sessions::Error::Backend(format!("drive heartbeat: {e:?}")))?;
    state::commit().map_err(|e| sessions::Error::Backend(format!("drive heartbeat: {e:?}")))?;
    ACTIVE_PAGE_DRIVES.with(|drives| {
        if let Some((current, last)) = drives.borrow_mut().get_mut(session) {
            if current == &claim {
                *last = live.beat_ms;
            }
        }
    });
    Ok(())
}

fn page_drive_finish(session: &str, claim: &str) {
    let active = ACTIVE_PAGE_DRIVES.with(|drives| drives.borrow().get(session).cloned());
    if !active.as_ref().is_some_and(|(current, _)| current == claim) {
        return;
    }
    let owned = map::finish_page_drive_claim(
        claim,
        || {
            ACTIVE_PAGE_DRIVES.with(|drives| {
                drives.borrow_mut().remove(session);
            })
        },
        || state::commit().is_ok(),
        || {
            state::get(&page_drive_key(session))
                .ok()
                .flatten()
                .and_then(|bytes| serde_json::from_slice::<PageDriveLive>(&bytes).ok())
                .map(|live| live.claim)
        },
        || {
            let _ = state::delete(&page_drive_key(session));
            let _ = state::commit();
        },
    );
    if owned {
        let _ = timers::cancel(&page_drive_timer(session, claim));
    }
}

fn page_drive_timer_fired(id: &str) {
    let Some((session, claim)) = id
        .strip_prefix("page-drive-watch/")
        .and_then(|part| part.split_once('/'))
    else {
        return;
    };
    if state::commit().is_err() {
        return;
    }
    let Ok(Some(bytes)) = state::get(&page_drive_key(session)) else {
        return;
    };
    let Ok(live) = serde_json::from_slice::<PageDriveLive>(&bytes) else {
        return;
    };
    if live.session != session
        || live.claim != claim
        || host_info::generation().ok() != Some(live.generation)
    {
        return;
    }
    if clock_ms().saturating_sub(live.beat_ms) < 2_000 {
        let _ = timers::after(id, 1_000);
        return;
    }
    finish_drive(&live.owner, session, live.turn, DriveOutcome::Interrupted);
    let _ = state::delete(&page_drive_key(session));
    let _ = state::commit();
}

crate::export!(Export with_types_in crate);

/// `watane:host/state`.
#[derive(Default)]
struct WitState {
    first_error: Option<StateError>,
    preview: bool,
    staged: HashMap<String, Option<Vec<u8>>>,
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
    fn preview() -> Self {
        Self {
            preview: true,
            ..Self::default()
        }
    }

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
        if let Err(StateError::TooLarge(limit)) = self.try_put(key, value) {
            return Err(TooLarge(limit));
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
        if self.preview {
            if let Some(value) = self.staged.get(key) {
                return Ok(value.clone());
            }
        }
        state::get(key).map_err(|error| self.latch(state_error(error)))
    }
    fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
        self.check()?;
        if value.len() > MAX_VALUE {
            return Err(StateError::TooLarge(MAX_VALUE));
        }
        if self.preview {
            self.staged.insert(key.to_string(), Some(value));
            return Ok(());
        }
        state::put(key, &value).map_err(|error| self.latch(state_error(error)))
    }
    fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
        self.check()?;
        if self.preview {
            self.staged.insert(key.to_string(), None);
            return Ok(());
        }
        state::delete(key).map_err(|error| self.latch(state_error(error)))
    }
    fn try_commit(&mut self) -> Result<(), StateError> {
        self.check()?;
        if self.preview {
            return Ok(());
        }
        state::commit().map_err(|error| self.latch(state_error(error)))
    }
}

/// The kernel's `Host` over `streams`, `timers`, `host-info`, the provider and `claude-session`.
/// Its `new_id` is never called: `call::run` keeps the counter in the call's buffer.
enum AccessMode {
    Unavailable,
    Probe(Rc<RefCell<Option<agent_kernel::manage::AccessQuestion>>>),
    Granted(agent_kernel::manage::AccessQuestion, String),
}

struct WitHost {
    access: AccessMode,
    effect_error: Option<String>,
    offered_profiles: Vec<agent_kernel::manage::OfferedProfile>,
    offered_skills: Vec<agent_kernel::skill_offers::OfferedSkill>,
    skill_collect_error: Option<String>,
}

impl Default for WitHost {
    fn default() -> Self {
        Self {
            access: AccessMode::Unavailable,
            effect_error: None,
            offered_profiles: Vec::new(),
            offered_skills: Vec::new(),
            skill_collect_error: None,
        }
    }
}

impl WitHost {
    fn is_probe(&self) -> bool {
        matches!(self.access, AccessMode::Probe(_))
    }
}

impl Host for WitHost {
    fn generation(&mut self) -> u64 {
        host_info::generation().unwrap_or(0)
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
        if self.is_probe() {
            return;
        }
        if let Err(error) = timers::after(id, delay_ms) {
            self.effect_error
                .get_or_insert_with(|| format!("timer after: {error:?}"));
        }
    }
    fn timer_cancel(&mut self, id: &str) {
        if self.is_probe() {
            return;
        }
        if let Err(error) = timers::cancel(id) {
            self.effect_error
                .get_or_insert_with(|| format!("timer cancel: {error:?}"));
        }
    }
    fn timer_firing_origin(&mut self) -> Option<String> {
        timers::firing_origin().ok().flatten()
    }
    /// `caller.connection()` (2.1, watane F-P2): the page's connection, else `none`.
    fn connection(&mut self) -> Option<String> {
        caller::connection().ok().flatten()
    }
    fn access_ask(
        &mut self,
        q: agent_kernel::manage::AccessQuestion,
    ) -> Result<String, agent_kernel::manage::AccessError> {
        match &self.access {
            AccessMode::Unavailable => Err(agent_kernel::manage::AccessError::NoMod),
            AccessMode::Probe(question) => {
                *question.borrow_mut() = Some(q);
                Err(agent_kernel::manage::AccessError::NoMod)
            }
            AccessMode::Granted(expected, id) if &q == expected => Ok(id.clone()),
            AccessMode::Granted(_, _) => Err(agent_kernel::manage::AccessError::NoMod),
        }
    }
    fn offers_profiles(&mut self) -> Vec<agent_kernel::manage::OfferedProfile> {
        self.offered_profiles.clone()
    }
    fn offers_skills(&mut self) -> Result<Vec<agent_kernel::skill_offers::OfferedSkill>, String> {
        match &self.skill_collect_error {
            Some(error) => Err(error.clone()),
            None => Ok(self.offered_skills.clone()),
        }
    }
    fn request(&mut self, request: Request) {
        if self.is_probe() {
            return;
        }
        match request {
            // Direct drives have no legacy provider stream key. Their Stop is sent to the
            // live provider before the kernel call commits; never silently lose a queued
            // legacy interrupt if a stream key unexpectedly appears here.
            Request::Interrupt { .. } => {
                panic!("legacy provider interrupt reached the 0.2 wrapper")
            }
            Request::Cancel { .. } => {}
            other => panic!("legacy host request reached the 0.2 wrapper: {other:?}"),
        }
    }
    fn open_stream(&mut self) -> Result<String, StreamError> {
        Err(StreamError::UnknownStream)
    }
    fn start_provider(&mut self, _launch: &str, _input: &str) -> Result<Started, String> {
        Err("legacy provider start reached the 0.2 wrapper".into())
    }
    fn cancel_stream(&mut self, stream: &str) {
        if self.is_probe() {
            return;
        }
        ACCESS_LEASES.with(|leases| {
            if let Some(handle) = leases.borrow_mut().remove(stream) {
                handle.abort();
            }
        });
    }
    fn push(&mut self, _stream: &str, _value: Value) -> Result<(), StreamError> {
        Err(StreamError::UnknownStream)
    }
    fn close_stream(&mut self, _stream: &str, _outcome: Outcome) {}
    fn resume_stream(&mut self, _stream: &str) {}
    fn https_start(&mut self, _request: &str) -> Result<String, String> {
        Err("legacy HTTP start reached the 0.2 wrapper".into())
    }
    fn tools_open(&mut self, _toolsets: &[String]) -> Result<String, String> {
        Err("legacy toolset open reached the 0.2 wrapper".into())
    }
    fn tools_describe(&mut self, _handle: &str) -> Result<Vec<Tool>, String> {
        Err("legacy toolset describe reached the 0.2 wrapper".into())
    }
    fn tools_call(
        &mut self,
        _handle: &str,
        _key: &str,
        _tool: &str,
        _args: &str,
    ) -> Result<String, String> {
        Err("legacy tool call reached the 0.2 wrapper".into())
    }
    fn tools_close(&mut self, _handle: &str) {}
}

/// Runs one crate call (S32 R1, `call::run`): `Ok` commits its writes, `Err` drops them.
fn run<T>(
    f: impl FnOnce(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
) -> Result<T, KernelError> {
    run_with_host(WitHost::default(), f)
}

fn run_with_host<T>(
    host: WitHost,
    f: impl FnOnce(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
) -> Result<T, KernelError> {
    let (result, _, host) = call::run(WitState::default(), host, f);
    match (result, host.effect_error) {
        (Err(error @ KernelError::State(_)), _) => Err(error),
        (_, Some(cause)) => Err(KernelError::Backend(cause)),
        (result, None) => result,
    }
}

/// Verify the page lease before collecting. A host-level collect error cannot
/// mark an adoption gone; the host skips an individual failing offering mod.
async fn collect_offers() -> Result<Vec<agent_kernel::manage::OfferedProfile>, KernelError> {
    run(|k| k.manage_profiles(&me(), None, 1).map(|_| ()))?;
    let offered = offers::profiles()
        .await
        .map_err(|code| KernelError::Backend(format!("offers collect: {}", refusal_name(code))))?
        .into_iter()
        .map(|o| agent_kernel::manage::OfferedProfile {
            name: o.name,
            description: o.description,
            profile: o.profile,
        })
        .collect();
    Ok(offered)
}

async fn collect_skills() -> Result<Vec<agent_kernel::skill_offers::OfferedSkill>, KernelError> {
    run(|k| k.adopted_skills(&me(), None, 1).map(|_| ()))?;
    collect_skills_for_answer().await
}
async fn collect_skills_for_answer(
) -> Result<Vec<agent_kernel::skill_offers::OfferedSkill>, KernelError> {
    skill_offers::skills()
        .await
        .map_err(|code| {
            KernelError::Backend(format!("skill offers collect: {}", refusal_name(code)))
        })
        .map(|items| {
            items
                .into_iter()
                .map(|o| agent_kernel::skill_offers::OfferedSkill {
                    name: o.name,
                    description: o.description,
                    files: o
                        .files
                        .into_iter()
                        .map(|f| agent_kernel::skill_offers::SkillFile {
                            path: f.path,
                            content: f.content,
                        })
                        .collect(),
                })
                .collect()
        })
}
async fn run_skills<T>(
    f: impl FnOnce(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
) -> Result<T, KernelError> {
    let offered_skills = collect_skills().await?;
    run_with_host(
        WitHost {
            offered_skills,
            ..WitHost::default()
        },
        f,
    )
}

async fn run_offers<T>(
    f: impl FnOnce(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
) -> Result<T, KernelError> {
    let offered = collect_offers().await?;
    let host = WitHost {
        offered_profiles: offered,
        ..WitHost::default()
    };
    run_with_host(host, f)
}

static NEXT_ACCESS: AtomicU64 = AtomicU64::new(1);

fn access_error(error: agent_access::AccessError) -> KernelError {
    use agent_access::AccessError as E;
    let cause = match error {
        E::NotPage => "not-page".into(),
        E::NoMod => "no-mod".into(),
        E::TooLarge => "too-large".into(),
        E::TooMany => "too-many".into(),
        E::Cancelled => "cancelled".into(),
        E::Refused(code) => format!("refused({})", refusal_name(code)),
    };
    KernelError::Backend(cause)
}

/// A preflight call captures the exact question, then aborts its buffered state.
/// The real call commits only after the awaited grant is available.
async fn run_access<T>(
    f: impl Fn(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
) -> Result<T, KernelError> {
    run_access_with_collections(f, Vec::new(), Vec::new()).await
}

async fn run_access_with_offers<T>(
    f: impl Fn(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
    offered_profiles: Vec<agent_kernel::manage::OfferedProfile>,
) -> Result<T, KernelError> {
    run_access_with_collections(f, offered_profiles, Vec::new()).await
}

async fn run_access_with_collections<T>(
    f: impl Fn(&mut CallKernel<WitState, WitHost>) -> Result<T, KernelError>,
    offered_profiles: Vec<agent_kernel::manage::OfferedProfile>,
    offered_skills: Vec<agent_kernel::skill_offers::OfferedSkill>,
) -> Result<T, KernelError> {
    let captured = Rc::new(RefCell::new(None));
    let probe = WitHost {
        access: AccessMode::Probe(captured.clone()),
        effect_error: None,
        offered_profiles: offered_profiles.clone(),
        offered_skills: offered_skills.clone(),
        skill_collect_error: None,
    };
    let (_, _, _) = call::run(WitState::preview(), probe, &f);
    let question = captured.borrow_mut().take();
    let Some(question) = question else {
        let host = WitHost {
            offered_profiles,
            offered_skills,
            ..WitHost::default()
        };
        return run_with_host(host, f);
    };
    let mut reader = agent_access::ask(map::access_question(question.clone()))
        .await
        .map_err(access_error)?;
    let id = format!(
        "access:{}:{}",
        host_info::generation().unwrap_or(0),
        NEXT_ACCESS.fetch_add(1, Ordering::Relaxed)
    );
    let host = WitHost {
        access: AccessMode::Granted(question, id.clone()),
        effect_error: None,
        offered_profiles,
        offered_skills,
        skill_collect_error: None,
    };
    let (result, _, host) = call::run(WitState::default(), host, f);
    let result = match host.effect_error {
        Some(cause) => Err(KernelError::Backend(cause)),
        None => result,
    };
    if result.is_ok() {
        let (abort, registration) = AbortHandle::new_pair();
        ACCESS_LEASES.with(|leases| {
            leases.borrow_mut().insert(id.clone(), abort);
        });
        drop(spawn_local(async move {
            let _ = Abortable::new(
                async {
                    while let Some(bytes) = reader.next().await {
                        if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                            let skill_pending =
                                run(|k| Ok(k.pending_skill_question(&id))).unwrap_or(false);
                            let (current_skills, skill_collect_error) = if skill_pending
                                && value == serde_json::json!({"type":"granted"})
                            {
                                map::skill_answer_collect(collect_skills_for_answer().await)
                            } else {
                                (Vec::new(), None)
                            };
                            let _ = run_with_host(
                                WitHost {
                                    offered_skills: current_skills,
                                    skill_collect_error,
                                    ..WitHost::default()
                                },
                                |k| {
                                    k.manage_on_item(&id, &value);
                                    Ok(())
                                },
                            );
                        }
                    }
                },
                registration,
            )
            .await;
            ACCESS_LEASES.with(|leases| {
                leases.borrow_mut().remove(&id);
            });
            let _ = run(|k| {
                k.manage_on_ended(&id);
                Ok(())
            });
        }));
    }
    result
}

/// 2.3: the owner is `caller.identity()`, never `who()`.
fn me() -> String {
    caller::identity().unwrap_or_default()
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

fn checkpoint(owner: &str, session: &str, turn: u64) -> Result<DrivePermit, sessions::Error> {
    run_client(|k| k.drive_checkpoint(owner, session, turn)).map_err(map::error)
}

fn finish_drive(owner: &str, session: &str, turn: u64, outcome: DriveOutcome) {
    let _ = run_client(|k| k.drive_end(owner, session, turn, outcome));
}

/// A host may drop the drive future when its page connection closes, without
/// polling `caller.on-cancel` again. Release the durable turn and provider slot
/// at that boundary as well as on the ordinary cancellation path.
struct DriveDrop {
    owner: String,
    session: String,
    turn: u64,
    finished: bool,
}

impl Drop for DriveDrop {
    fn drop(&mut self) {
        if !self.finished {
            finish_drive(
                &self.owner,
                &self.session,
                self.turn,
                DriveOutcome::Interrupted,
            );
        }
    }
}

/// Keep an awaited host operation fenced by cancellation and the native Stop.
async fn await_step<T>(
    operation: impl Future<Output = T>,
    owner: &str,
    session: &str,
    turn: u64,
) -> Result<T, sessions::Error> {
    pin_mut!(operation);
    loop {
        let wake = async {
            let cancelled = caller::on_cancel();
            let tick = monotonic_clock::wait_for(50_000_000);
            pin_mut!(cancelled, tick);
            matches!(select(cancelled, tick).await, Either::Left(_))
        };
        pin_mut!(wake);
        match select(operation.as_mut(), wake).await {
            Either::Left((result, _)) => return Ok(result),
            Either::Right((true, _)) => {
                finish_drive(owner, session, turn, DriveOutcome::Interrupted);
                return Err(sessions::Error::Backend(
                    "cancelled: caller dropped drive".into(),
                ));
            }
            Either::Right((false, _)) => {
                role_live_beat(session)?;
                if let DrivePermit::Stopped(stop) = checkpoint(owner, session, turn)? {
                    return Err(sessions::Error::Backend(format!("turn stopped: {stop:?}")));
                }
            }
        }
    }
}

async fn deliver_claude_answers(
    owner: &str,
    session: &str,
    turn: u64,
    provider_session: &str,
    immediate: Vec<agent_kernel::AnswerIntent>,
    delivered: &mut HashSet<String>,
) -> Result<(), sessions::Error> {
    let pending =
        run_client(|k| k.pending_answer_intents(owner, session, turn)).unwrap_or_default();
    for answer in immediate.into_iter().chain(pending.clone()) {
        if delivered.contains(&answer.ask) {
            continue;
        }
        // The quota cap's denial is intentionally not stored as an ask. Every
        // other provider answer must still be pending in the current turn.
        let quota = matches!(&answer.decision, agent_kernel::AnswerDecision::Deny(reason) if reason == "quota");
        if !quota {
            let current = run_client(|k| k.pending_answer_intents(owner, session, turn))
                .map_err(map::error)?;
            if !current.contains(&answer) {
                continue;
            }
        }
        let decision = match answer.decision {
            agent_kernel::AnswerDecision::Allow(input) => {
                crate::watane::host::claude_types::Decision::Allow(input)
            }
            agent_kernel::AnswerDecision::Deny(reason) => {
                crate::watane::host::claude_types::Decision::Deny(reason)
            }
            agent_kernel::AnswerDecision::None => crate::watane::host::claude_types::Decision::None,
        };
        if let Err(error) = await_step(
            provider::answer(provider_session.to_string(), answer.ask.clone(), decision),
            owner,
            session,
            turn,
        )
        .await?
        {
            let cause = format!("provider answer: {error:?}");
            finish_drive(owner, session, turn, DriveOutcome::Failed(cause.clone()));
            return Err(sessions::Error::Backend(cause));
        }
        delivered.insert(answer.ask);
    }
    Ok(())
}

fn attachment_key(owner: &str) -> String {
    map::attachment_key(owner)
}
fn attachment_state_key(owner: &str) -> String {
    map::attachment_state_key(owner)
}
fn attachment_claim(session: &str, reader: u64) -> String {
    format!("{session}/{reader}")
}

/// The host accepts a reader only after the page receives its attachment record.
/// A zero-byte nonblocking write verifies its current generation at the ask itself.
async fn owner_reader_present(owner: &str, session: &str) -> bool {
    let Ok(Some(bytes)) = state::get(&attachment_state_key(owner)) else {
        return false;
    };
    let claim = std::str::from_utf8(&bytes).unwrap_or("");
    let Some(reader) = claim
        .strip_prefix(&format!("{session}/"))
        .and_then(|n| n.parse::<u64>().ok())
    else {
        return false;
    };
    reader_stream::write(attachment_key(owner), reader, Vec::new(), 0)
        .await
        .is_ok()
}

/// Host items are at most 64 KiB; frame a larger JSON item across bounded host writes.
async fn write_attachment_item(
    key: &str,
    reader: u64,
    bytes: Vec<u8>,
    active: &Cell<bool>,
) -> bool {
    const FRAME: usize = 16 * 1024;
    let frames: Vec<Vec<u8>> = if bytes.len() <= 60 * 1024 {
        vec![bytes]
    } else {
        let count = bytes.len().div_ceil(FRAME);
        bytes
            .chunks(FRAME)
            .enumerate()
            .map(|(index, chunk)| {
                let mut hex = String::with_capacity(chunk.len() * 2);
                for byte in chunk {
                    use std::fmt::Write;
                    let _ = write!(hex, "{byte:02x}");
                }
                serde_json::to_vec(&serde_json::json!({"_meta":{"watane":{
                    "type":"wire-part", "n":index + 1, "m":count, "hex":hex
                }}}))
                .unwrap_or_default()
            })
            .collect()
    };
    for frame in frames {
        let mut sent = false;
        for _ in 0..20 {
            match reader_stream::write(key.to_owned(), reader, frame.clone(), 100).await {
                Ok(()) => {
                    active.set(true);
                    sent = true;
                    break;
                }
                Err(reader_stream::Error::ReaderGone) if !active.get() => {
                    monotonic_clock::wait_for(50_000_000).await;
                }
                Err(_) => break,
            }
        }
        if !sent {
            return true;
        }
    }
    false
}

async fn drive_claude(
    owner: &str,
    intent: &agent_kernel::DriveIntent,
) -> Result<(), sessions::Error> {
    let session = &intent.session;
    let turn = intent.turn;
    if let DrivePermit::Stopped(stop) = checkpoint(owner, session, turn)? {
        return match stop {
            Stop::Completed => Ok(()),
            other => Err(sessions::Error::Backend(format!("turn stopped: {other:?}"))),
        };
    }
    let launch = intent
        .launch
        .as_deref()
        .ok_or_else(|| sessions::Error::Backend("the Claude drive has no launch".into()))?;
    let input = agent_kernel::input_text(&intent.input);
    let started = async {
        let mut ready = Box::pin(provider::start(
            session.to_string(),
            launch.to_string(),
            input,
            intent.toolsets.clone(),
        ));
        let mut shown = None;
        loop {
            let tick = monotonic_clock::wait_for(50_000_000);
            pin_mut!(tick);
            match await_step(
                map::start_tick(ready.as_mut(), tick, || {
                    role_live_beat(session)?;
                    if let DrivePermit::Stopped(stop) = checkpoint(owner, session, turn)? {
                        return Err(sessions::Error::Backend(format!("turn stopped: {stop:?}")));
                    }
                    Ok(())
                }),
                owner,
                session,
                turn,
            )
            .await??
            {
                Some(result) => {
                    return Ok(result
                        .map(|started| (started.session, started.direct, started.identity))
                        .map_err(map::start_error));
                }
                None => {}
            }
            if let Some(what) =
                await_step(provider::consent(session.to_string()), owner, session, turn).await?
            {
                if shown.as_deref() != Some(what.as_str()) {
                    run_client(|k| {
                        k.drive_claude_event_with_owner(
                            owner,
                            session,
                            turn,
                            ProviderEvent::Consent(Some(what.clone())),
                            false,
                        )
                    })
                    .map_err(map::error)?;
                    shown = Some(what);
                }
            }
        }
    };
    let started = started.await?;
    let (provider_session, direct, identity) = match started {
        Ok(provider_session) => provider_session,
        Err(cause) => {
            finish_drive(owner, session, turn, DriveOutcome::Failed(cause.clone()));
            return Err(sessions::Error::Backend(cause));
        }
    };
    if let Some(identity) = identity {
        if let Err(error) = run_client(|k| k.set_tool_identity(owner, session, &identity)) {
            let _ = provider::interrupt(provider_session.clone()).await;
            finish_drive(
                owner,
                session,
                turn,
                DriveOutcome::Failed(error.to_string()),
            );
            return Err(map::error(error));
        }
    }
    live_claude_start(session, owner, turn, &provider_session);
    let result: Result<(), sessions::Error> = async {
        if let DrivePermit::Stopped(stop) = claude_checkpoint(owner, session, turn).await? {
            return match stop {
                Stop::Completed => Ok(()),
                other => Err(sessions::Error::Backend(format!("turn stopped: {other:?}"))),
            };
        }
        let mut events = await_step(
            provider::events(provider_session.clone()),
            owner,
            session,
            turn,
        )
        .await?;
        let mut adapter = if direct {
            agent_kernel::adapters::claude::ClaudeAdapter::new()
        } else {
            agent_kernel::adapters::claude::ClaudeAdapter::checked()
        };
        let mut delivered = HashSet::new();
        let mut saw_event = false;
        loop {
            if let DrivePermit::Stopped(stop) = claude_checkpoint(owner, session, turn).await? {
                return match stop {
                    Stop::Completed => Ok(()),
                    other => Err(sessions::Error::Backend(format!("turn stopped: {other:?}"))),
                };
            }
            // A WIT stream read is an async host operation. Keep the same read
            // pending across heartbeat ticks: dropping it on every tick can
            // cancel a result that arrives after the tick on a loaded host.
            let next = events.next();
            pin_mut!(next);
            let bytes = loop {
                let wake = async {
                    let cancelled = caller::on_cancel();
                    let tick = monotonic_clock::wait_for(50_000_000);
                    pin_mut!(cancelled, tick);
                    matches!(select(cancelled, tick).await, Either::Left(_))
                };
                pin_mut!(wake);
                match select(next.as_mut(), wake).await {
                    Either::Left((bytes, _)) => break bytes,
                    Either::Right((false, _)) => {
                        role_live_beat(session)?;
                        if let DrivePermit::Stopped(stop) = claude_checkpoint(owner, session, turn).await? {
                            return match stop {
                                Stop::Completed => Ok(()),
                                other => Err(sessions::Error::Backend(format!(
                                    "turn stopped: {other:?}"
                                ))),
                            };
                        }
                        deliver_claude_answers(
                            owner,
                            session,
                            turn,
                            &provider_session,
                            vec![],
                            &mut delivered,
                        )
                        .await?;
                    }
                    Either::Right((true, _)) => {
                        finish_drive(owner, session, turn, DriveOutcome::Interrupted);
                        return Err(sessions::Error::Backend(
                            "cancelled: caller dropped drive".into(),
                        ));
                    }
                }
            };
            let Some(bytes) = bytes else {
                // An interrupt can make Claude close the stream before Stop has committed.
                // Keep the live provider route until that call finishes, then honor its turn.
                if let DrivePermit::Stopped(stop) = claude_checkpoint(owner, session, turn).await? {
                    return match stop {
                        Stop::Completed => Ok(()),
                        other => Err(sessions::Error::Backend(format!("turn stopped: {other:?}"))),
                    };
                }
                break;
            };
            saw_event = true;
            if let DrivePermit::Stopped(stop) = claude_checkpoint(owner, session, turn).await? {
                return match stop {
                    Stop::Completed => Ok(()),
                    other => Err(sessions::Error::Backend(format!("turn stopped: {other:?}"))),
                };
            }
            if let Ok(item) = serde_json::from_slice::<Value>(&bytes) {
                let kind = item.get("type").and_then(Value::as_str);
                if matches!(kind, Some("provider-ended" | "error")) {
                    let cause = item
                        .get(if kind == Some("error") {
                            "code"
                        } else {
                            "cause"
                        })
                        .and_then(Value::as_str)
                        .unwrap_or("unreadable")
                        .to_owned();
                    finish_drive(
                        owner,
                        session,
                        turn,
                        DriveOutcome::ProviderEnded {
                            cause: Some(cause.clone()),
                        },
                    );
                    return Err(sessions::Error::Backend(cause));
                }
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let facts = facts(&bytes);
            let events: Vec<ProviderEvent> = if facts.is_empty() {
                unread_init(&bytes)
                    .then_some(ProviderEvent::Folder(None))
                    .into_iter()
                    .chain(
                        adapter
                            .line(&bytes, now)
                            .into_iter()
                            .map(ProviderEvent::Out),
                    )
                    .collect()
            } else {
                facts
                    .into_iter()
                    .map(|fact| match fact {
                        Fact::Workspace(workspace) => ProviderEvent::Workspace(workspace),
                        Fact::ConsentPending(what) => ProviderEvent::Consent(Some(what)),
                        Fact::Session(uuid) => ProviderEvent::ClaudeSession(uuid),
                        Fact::Folder(folder) => ProviderEvent::Folder(folder),
                    })
                    .collect()
            };
            for event in events {
                if let DrivePermit::Stopped(stop) = claude_checkpoint(owner, session, turn).await? {
                    return match stop {
                        Stop::Completed => Ok(()),
                        other => Err(sessions::Error::Backend(format!("turn stopped: {other:?}"))),
                    };
                }
                let present = if matches!(&event, ProviderEvent::Out(out) if out.entry.as_ref().is_some_and(|e| e.kind == Kind::Ask)) {
                    owner_reader_present(owner, session).await
                } else { false };
                let called = run_client(|k| {
                    k.drive_claude_event_with_owner(owner, session, turn, event, present)
                })
                .map_err(map::error)?;
                deliver_claude_answers(
                    owner,
                    session,
                    turn,
                    &provider_session,
                    called.value,
                    &mut delivered,
                )
                .await?;
            }
            role_live_beat(session)?;
            if let DrivePermit::Stopped(stop) = claude_checkpoint(owner, session, turn).await? {
                return match stop {
                    Stop::Completed => Ok(()),
                    other => Err(sessions::Error::Backend(format!("turn stopped: {other:?}"))),
                };
            }
        }
        let cause = if saw_event {
            "provider-ended"
        } else {
            "provider-unavailable"
        };
        finish_drive(
            owner,
            session,
            turn,
            DriveOutcome::ProviderEnded {
                cause: Some(cause.into()),
            },
        );
        Err(sessions::Error::Backend(cause.into()))
    }
    .await;
    // On caller cancellation Watane cancels descendant work, including the returned
    // events task and its host-owned Claude session. A new async mod call from this task
    // cannot complete, so awaiting provider::interrupt here would strand the role key.
    // Other non-completed exits still ask the provider to interrupt. Detach
    // that subtask: an interrupt may wait for Claude's acknowledgement, but
    // the failed role caller must settle without cancelling the request.
    let already_interrupted = live_claude_end(session, turn, &provider_session);
    if result.is_err() && !caller::cancelled() && !already_interrupted {
        drop(spawn_local(async move {
            let _ = provider::interrupt(provider_session).await;
        }));
    }
    result
}

fn http_request(intent: &str) -> Result<(String, HttpRequest), sessions::Error> {
    let value: Value = serde_json::from_str(intent)
        .map_err(|e| sessions::Error::Backend(format!("request: {e}")))?;
    let url = value["url"]
        .as_str()
        .ok_or_else(|| sessions::Error::Backend("request: url".into()))?;
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| sessions::Error::Backend("request: scheme".into()))?;
    let (authority, path) = rest
        .split_once('/')
        .ok_or_else(|| sessions::Error::Backend("request: path".into()))?;
    let account = value["account"].as_str().unwrap_or("openai").to_string();
    let body = value["body"]
        .as_str()
        .ok_or_else(|| sessions::Error::Backend("request: body".into()))?
        .as_bytes()
        .to_vec();
    let headers = Fields::new();
    if let Some(fields) = value["headers"].as_object() {
        for (name, value) in fields {
            let text = value
                .as_str()
                .ok_or_else(|| sessions::Error::Backend("request: header".into()))?;
            headers
                .append(name, text.as_bytes())
                .map_err(|e| sessions::Error::Backend(format!("request header: {e:?}")))?;
        }
    }
    let (trailers_writer, trailers) = crate::wit_future::new(|| Ok(None));
    drop(trailers_writer);
    let (mut writer, reader) = crate::wit_stream::new::<u8>();
    drop(spawn_local(async move {
        let _ = writer.write_all(body).await;
    }));
    let (request, _sent) = HttpRequest::new(headers, Some(reader), trailers, None);
    request
        .set_method(&Method::Post)
        .map_err(|e| sessions::Error::Backend(format!("request method: {e:?}")))?;
    request
        .set_scheme(Some(match scheme {
            "https" => &Scheme::Https,
            "http" => &Scheme::Http,
            _ => return Err(sessions::Error::Backend("request: scheme".into())),
        }))
        .map_err(|e| sessions::Error::Backend(format!("request scheme: {e:?}")))?;
    request
        .set_authority(Some(authority))
        .map_err(|e| sessions::Error::Backend(format!("request authority: {e:?}")))?;
    request
        .set_path_with_query(Some(&format!("/{path}")))
        .map_err(|e| sessions::Error::Backend(format!("request path: {e:?}")))?;
    Ok((account, request))
}

fn sse_data(frame: &[u8]) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    for line in frame.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if let Some(rest) = line.strip_prefix(b"data:") {
            if !data.is_empty() {
                data.push(b'\n');
            }
            data.extend_from_slice(rest.strip_prefix(b" ").unwrap_or(rest));
        }
    }
    (!data.is_empty() && data != b"[DONE]").then_some(data)
}

fn account_error(error: accounts::Error) -> String {
    use accounts::Error as E;
    match error {
        E::Destination => "destination".into(),
        E::ForbiddenHeader(name) => format!("forbidden-header({name})"),
        E::TooLarge => "too-large".into(),
        E::NoApp => "no-app".into(),
        E::NoAccount => "no-account".into(),
        E::ConsentRefused(what) => format!("consent-refused({what})"),
        E::Gone => "gone".into(),
        E::Failed(cause) => format!("failed({cause})"),
        E::Http(code) => format!("http({code:?})"),
        E::Refused(code) => format!("refused({})", refusal_name(code)),
    }
}

fn tool_failure(error: agent_tools::ToolsError) -> ToolFailure {
    use agent_tools::ToolsError as E;
    match error {
        E::NotGranted => ToolFailure {
            code: "not-granted".into(),
            message: "toolset not granted".into(),
        },
        E::UnknownTool => ToolFailure {
            code: "unknown-tool".into(),
            message: "unknown tool".into(),
        },
        E::NotYours => ToolFailure {
            code: "not-yours".into(),
            message: "toolset is not owned by this caller".into(),
        },
        E::ConsentRefused(what) => ToolFailure {
            code: "consent-refused".into(),
            message: what,
        },
        E::Cancelled => ToolFailure {
            code: "cancelled".into(),
            message: "tool call cancelled".into(),
        },
        E::Refused(code) => ToolFailure {
            code: "refused".into(),
            message: refusal_name(code).into(),
        },
    }
}

async fn drive_openai(
    owner: &str,
    intent: &agent_kernel::DriveIntent,
) -> Result<(), sessions::Error> {
    let session = &intent.session;
    let turn = intent.turn;
    let mut next = intent
        .request
        .clone()
        .map(OpenAiNext::Request)
        .unwrap_or(OpenAiNext::AwaitTools);
    let mut toolset: Option<Rc<SessionToolsEntry>> = None;
    loop {
        if let DrivePermit::Stopped(stop) = checkpoint(owner, session, turn)? {
            return match stop {
                Stop::Completed => Ok(()),
                other => Err(sessions::Error::Backend(format!("turn stopped: {other:?}"))),
            };
        }
        let request_json = match next {
            OpenAiNext::Request(request) => request,
            OpenAiNext::Done => return Ok(()),
            OpenAiNext::WaitUntil(until) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                await_step(
                    monotonic_clock::wait_for(until.saturating_sub(now).saturating_mul(1_000_000)),
                    owner,
                    session,
                    turn,
                )
                .await?;
                let resumed = run_client(|k| k.drive_openai_end(owner, session, turn, None))
                    .map_err(map::error)?;
                next = resumed.value.unwrap_or(OpenAiNext::Done);
                continue;
            }
            OpenAiNext::AwaitTools => {
                if toolset.is_none() {
                    let names = run_client(|k| k.toolset_begin(owner, session, turn))
                        .map_err(map::error)?;
                    if let Some(names) = names {
                        let boot = host_info::generation().unwrap_or(0);
                        let existing = LIVE_OPENAI_TOOLS
                            .with(|live| live.borrow().get(session).cloned())
                            .filter(|entry| entry.owner == owner && entry.boot == boot);
                        let opened = if let Some(existing) = existing {
                            existing
                        } else {
                            let opening = match agent_tools::open(&names) {
                                Ok(opening) => opening,
                                Err(error) => {
                                    let cause = map::tools_error(error);
                                    let called = run_client(|k| {
                                        k.toolset_failed(owner, session, turn, &cause)
                                    })
                                    .map_err(map::error)?;
                                    next = called.value.unwrap_or(OpenAiNext::Done);
                                    continue;
                                }
                            };
                            let owner_progress = owner.to_string();
                            let session_progress = session.to_string();
                            drop(spawn_local(async move {
                                let mut progress = opening.progress;
                                while let Some(item) = progress.next().await {
                                    let crate::watane::host::claude_types::Progress::ConsentPending(
                                        what,
                                    ) = item;
                                    let _ = run_client(|k| {
                                        k.toolset_progress(
                                            &owner_progress,
                                            &session_progress,
                                            turn,
                                            &what,
                                        )
                                    });
                                }
                            }));
                            let parent = match await_step(
                                async { opening.toolset.await },
                                owner,
                                session,
                                turn,
                            )
                            .await?
                            {
                                Ok(opened) => opened,
                                Err(error) => {
                                    let cause = map::tools_error(error);
                                    let called = run_client(|k| {
                                        k.toolset_failed(owner, session, turn, &cause)
                                    })
                                    .map_err(map::error)?;
                                    next = called.value.unwrap_or(OpenAiNext::Done);
                                    continue;
                                }
                            };
                            if let DrivePermit::Stopped(stop) = checkpoint(owner, session, turn)? {
                                return match stop {
                                    Stop::Completed => Ok(()),
                                    other => Err(sessions::Error::Backend(format!(
                                        "turn stopped: {other:?}"
                                    ))),
                                };
                            }
                            let session_tools = match parent.open_session() {
                                Ok(tools) => tools,
                                Err(error) => {
                                    let cause = map::tools_error(error);
                                    let called = run_client(|k| {
                                        k.toolset_failed(owner, session, turn, &cause)
                                    })
                                    .map_err(map::error)?;
                                    next = called.value.unwrap_or(OpenAiNext::Done);
                                    continue;
                                }
                            };
                            let identity = session_tools.identity().map_err(|error| {
                                sessions::Error::Backend(map::tools_error(error))
                            })?;
                            run_client(|k| k.set_tool_identity(owner, session, &identity))
                                .map_err(map::error)?;
                            let entry = Rc::new(SessionToolsEntry {
                                owner: owner.into(),
                                boot,
                                parent,
                                tools: session_tools,
                            });
                            LIVE_OPENAI_TOOLS.with(|live| {
                                live.borrow_mut().insert(session.into(), entry.clone());
                            });
                            entry
                        };
                        let tools = match opened.parent.describe() {
                            Ok(tools) => tools
                                .into_iter()
                                .map(|tool| Tool {
                                    name: tool.name,
                                    description: tool.description,
                                    input_schema: tool.input_schema,
                                    parallel: tool.parallel,
                                    idempotent: tool.idempotent,
                                })
                                .collect(),
                            Err(error) => {
                                let cause = map::tools_error(error);
                                let called =
                                    run_client(|k| k.toolset_failed(owner, session, turn, &cause))
                                        .map_err(map::error)?;
                                next = called.value.unwrap_or(OpenAiNext::Done);
                                continue;
                            }
                        };
                        let described =
                            run_client(|k| k.toolset_described(owner, session, turn, tools))
                                .map_err(map::error)?;
                        toolset = Some(opened);
                        next = described.value.unwrap_or(OpenAiNext::Done);
                        continue;
                    }
                }
                let ready =
                    run_client(|k| k.tool_calls_ready(owner, session, turn)).map_err(map::error)?;
                if ready.value.is_empty() {
                    let resumed = run_client(|k| k.drive_openai_end(owner, session, turn, None))
                        .map_err(map::error)?;
                    next = resumed.value.unwrap_or(OpenAiNext::Done);
                    continue;
                }
                let mut continuation = None;
                for call in ready.value {
                    if let DrivePermit::Stopped(stop) = checkpoint(owner, session, turn)? {
                        return match stop {
                            Stop::Completed => Ok(()),
                            other => {
                                Err(sessions::Error::Backend(format!("turn stopped: {other:?}")))
                            }
                        };
                    }
                    let result = if let Some(opened) = &toolset {
                        await_step(
                            opened.tools.call(call.key, call.tool, call.args),
                            owner,
                            session,
                            turn,
                        )
                        .await?
                        .map_err(tool_failure)
                    } else {
                        Err(ToolFailure {
                            code: "not-granted".into(),
                            message: "no toolset is open".into(),
                        })
                    };
                    let ended = run_client(|k| {
                        k.tool_call_end(owner, session, turn, &call.call_id, result)
                    })
                    .map_err(map::error)?;
                    if ended.value.is_some() {
                        continuation = ended.value;
                    }
                }
                next = continuation.unwrap_or(OpenAiNext::AwaitTools);
                continue;
            }
        };
        let (account, request) = http_request(&request_json)?;
        let sending = match accounts::send(&account, request) {
            Ok(sending) => sending,
            Err(error) => {
                let cause = account_error(error);
                let called = run_client(|k| k.drive_openai_end(owner, session, turn, Some(&cause)))
                    .map_err(map::error)?;
                next = called.value.unwrap_or(OpenAiNext::Done);
                continue;
            }
        };
        let owner_progress = owner.to_string();
        let session_progress = session.to_string();
        drop(spawn_local(async move {
            let mut progress = sending.progress;
            while let Some(item) = progress.next().await {
                let crate::watane::host::claude_types::Progress::ConsentPending(what) = item;
                let _ = run_client(|k| {
                    k.drive_openai_progress(&owner_progress, &session_progress, turn, &what)
                });
            }
        }));
        let response = await_step(async { sending.response.await }, owner, session, turn).await?;
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                let cause = account_error(error);
                let called = run_client(|k| k.drive_openai_end(owner, session, turn, Some(&cause)))
                    .map_err(map::error)?;
                next = called.value.unwrap_or(OpenAiNext::Done);
                continue;
            }
        };
        let status = response.get_status_code();
        let content_type = response
            .get_headers()
            .get("content-type")
            .first()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let head = run_client(|k| k.drive_openai_head(owner, session, turn, status, &content_type))
            .map_err(map::error)?;
        if let Some(continuation) = head.value {
            next = continuation;
            continue;
        }
        let (done_writer, done) = crate::wit_future::new(|| Ok(()));
        drop(done_writer);
        let (mut body, trailers) = Response::consume_body(response, done);
        let mut frame = Vec::new();
        let mut continuation = None;
        loop {
            let byte = await_step(body.next(), owner, session, turn).await?;
            let Some(byte) = byte else { break };
            frame.push(byte);
            role_live_beat(session)?;
            if frame.len() > 2_000_000 {
                continuation = Some(
                    run_client(|k| {
                        k.drive_openai_end(owner, session, turn, Some("response-too-large"))
                    })
                    .map_err(map::error)?
                    .value
                    .unwrap_or(OpenAiNext::Done),
                );
                break;
            }
            if !(frame.ends_with(b"\n\n") || frame.ends_with(b"\r\n\r\n")) {
                continue;
            }
            let data = if (200..300).contains(&status) {
                sse_data(&frame)
            } else {
                Some(std::mem::take(&mut frame))
            };
            frame.clear();
            if let Some(data) = data {
                let called = run_client(|k| k.drive_openai_event(owner, session, turn, &data))
                    .map_err(map::error)?;
                if called.value.is_some() {
                    continuation = called.value;
                    break;
                }
            }
        }
        drop(body);
        drop(trailers);
        if let Some(step) = continuation {
            next = step;
            continue;
        }
        if !frame.is_empty() {
            let data = if (200..300).contains(&status) {
                sse_data(&frame)
            } else {
                Some(frame)
            };
            if let Some(data) = data {
                let called = run_client(|k| k.drive_openai_event(owner, session, turn, &data))
                    .map_err(map::error)?;
                if let Some(step) = called.value {
                    next = step;
                    continue;
                }
            }
        }
        let called =
            run_client(|k| k.drive_openai_end(owner, session, turn, None)).map_err(map::error)?;
        next = called.value.unwrap_or(OpenAiNext::Done);
    }
}

async fn drive_session(owner: &str, session: &str) -> Result<(), sessions::Error> {
    let intent = run_client(|k| k.drive_begin(owner, session)).map_err(map::error)?;
    drive_intent(owner, &intent).await
}

async fn drive_intent(
    owner: &str,
    intent: &agent_kernel::DriveIntent,
) -> Result<(), sessions::Error> {
    let session = &intent.session;
    let mut drop_guard = DriveDrop {
        owner: owner.into(),
        session: session.clone(),
        turn: intent.turn,
        finished: false,
    };
    let page_claim = if owner == "page" {
        match page_drive_begin(owner, session, intent.turn) {
            Ok(claim) => Some(claim),
            Err(error) => {
                finish_drive(
                    owner,
                    session,
                    intent.turn,
                    DriveOutcome::Failed(format!("{error:?}")),
                );
                return Err(error);
            }
        }
    } else {
        None
    };
    let result = match intent.backend {
        Backend::Claude => drive_claude(owner, intent).await,
        Backend::Openai => drive_openai(owner, intent).await,
    };
    if let Err(error) = &result {
        finish_drive(
            owner,
            session,
            intent.turn,
            DriveOutcome::Failed(map::drive_error_cause(error)),
        );
    }
    drop_guard.finished = true;
    if let Some(claim) = page_claim {
        page_drive_finish(session, &claim);
    }
    result
}

/// Direct attachment replays committed entries and returns an in-band error on refusal.
async fn attach_owner(session: String, after: u64, caps: String) -> sessions::Attachment {
    let owner = me();
    let snapshot_only =
        serde_json::from_str::<Value>(&caps).is_ok_and(|value| value["snapshot"] == true);
    let snapshot = run_client(|k| k.attach_snapshot(&owner, &session, after));
    let detach = serde_json::from_str::<Value>(&caps)
        .ok()
        .and_then(|value| value["detach"].as_u64());
    if let (Ok(_), Some(reader)) = (&snapshot, detach) {
        let current = state::get(&attachment_state_key(&owner)).ok().flatten();
        if current.as_deref() == Some(attachment_claim(&session, reader).as_bytes()) {
            let _ = reader_stream::close(&attachment_key(&owner));
        }
        let (writer, body) = crate::wit_stream::new();
        drop(writer);
        return sessions::Attachment { reader: 0, body };
    }
    let hosted = if owner == "page" && snapshot.is_ok() && !snapshot_only && detach.is_none() {
        let key = attachment_key(&owner);
        if reader_stream::open(&key).is_ok() {
            reader_stream::attach(&key).ok().and_then(|attachment| {
                let bytes = attachment_claim(&session, attachment.reader);
                state::put(&attachment_state_key(&owner), bytes.as_bytes()).ok()?;
                state::commit().ok()?;
                Some(attachment)
            })
        } else {
            None
        }
    } else {
        None
    };
    let hosted_reader = hosted.as_ref().map(|a| a.reader);
    let hosted_key = attachment_key(&owner);
    let (mut writer, reader) = crate::wit_stream::new();
    drop(spawn_local(async move {
        let reader_active = Cell::new(false);
        macro_rules! send_item {
            ($bytes:expr) => {{
                let bytes = $bytes;
                if let Some(reader) = hosted_reader {
                    let failed =
                        write_attachment_item(&hosted_key, reader, bytes, &reader_active).await;
                    if failed {
                        let current = state::get(&attachment_state_key(&owner)).ok().flatten();
                        if current.as_deref() == Some(attachment_claim(&session, reader).as_bytes())
                        {
                            let _ = reader_stream::close(&hosted_key);
                        }
                    }
                    failed
                } else {
                    writer.write_one(bytes).await.is_some()
                }
            }};
        }

        let mut cursor = after;
        let mut last_turn = None;
        let mut last_queue = None;
        let mut last_usage = None;
        let items = match snapshot {
            Ok(snapshot) => {
                cursor = snapshot.through;
                last_turn = Some(snapshot.turn.to_json());
                last_queue = Some(snapshot.queue.clone());
                last_usage = snapshot.usage.clone();
                let mut items: Vec<Value> = snapshot.replay.iter()
                    .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                    .map(|entry| serde_json::json!({"_meta":{"watane":{"type":"entry","entry":entry}}}))
                    .collect();
                items.push(serde_json::json!({"_meta":{"watane":{"type":"synced","through":snapshot.through}}}));
                items.push(serde_json::json!({"_meta":{"watane":{"type":"turn","state":snapshot.turn.to_json()}}}));
                items.push(serde_json::json!({"_meta":{"watane":snapshot.queue}}));
                if let Some(usage) = snapshot.usage {
                    items.push(serde_json::json!({"_meta":{"watane":usage}}));
                }
                items
            }
            Err(error) => {
                vec![serde_json::json!({"_meta":{"watane":map::attach_error(error)}})]
            }
        };
        for item in items {
            let Ok(bytes) = serde_json::to_vec(&item) else {
                break;
            };
            if send_item!(bytes) {
                return;
            }
        }
        if snapshot_only || last_turn.is_none() {
            return;
        }
        let mut reader_end = hosted_reader
            .map(|reader| Box::pin(reader_stream::reader_ended(hosted_key.clone(), reader)));
        loop {
            if let Some(waiting) = reader_end.as_mut() {
                let tick = monotonic_clock::wait_for(50_000_000);
                pin_mut!(tick);
                if let Either::Right((result, _)) = select(tick, waiting.as_mut()).await {
                    if matches!(result, Ok(reader_stream::End::ReaderGone)) {
                        let current = state::get(&attachment_state_key(&owner)).ok().flatten();
                        if current.as_deref()
                            == hosted_reader
                                .map(|n| attachment_claim(&session, n))
                                .as_deref()
                                .map(str::as_bytes)
                        {
                            let _ = reader_stream::close(&hosted_key);
                        }
                    }
                    return;
                }
            } else {
                monotonic_clock::wait_for(50_000_000).await;
            }

            if caller::cancelled() || state::commit().is_err() {
                break;
            }
            let snapshot = match run_client(|k| k.attach_snapshot(&owner, &session, cursor)) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    let value = serde_json::json!({"_meta":{"watane":map::attach_error(error)}});
                    if let Ok(bytes) = serde_json::to_vec(&value) {
                        let _ = send_item!(bytes);
                    }
                    break;
                }
            };
            for line in &snapshot.replay {
                if let Ok(entry) = serde_json::from_str::<Value>(line) {
                    let value =
                        serde_json::json!({"_meta":{"watane":{"type":"entry","entry":entry}}});
                    if let Ok(bytes) = serde_json::to_vec(&value) {
                        if send_item!(bytes) {
                            return;
                        }
                    }
                }
            }
            cursor = snapshot.through;
            let turn = snapshot.turn.to_json();
            if last_turn.as_ref() != Some(&turn) {
                last_turn = Some(turn.clone());
                let value = serde_json::json!({"_meta":{"watane":{"type":"turn","state":turn}}});
                if let Ok(bytes) = serde_json::to_vec(&value) {
                    if send_item!(bytes) {
                        return;
                    }
                }
            }
            if last_queue.as_ref() != Some(&snapshot.queue) {
                last_queue = Some(snapshot.queue.clone());
                let value = serde_json::json!({"_meta":{"watane":snapshot.queue}});
                if let Ok(bytes) = serde_json::to_vec(&value) {
                    if send_item!(bytes) {
                        return;
                    }
                }
            }
            if last_usage != snapshot.usage {
                last_usage = snapshot.usage.clone();
                if let Some(usage) = snapshot.usage {
                    let value = serde_json::json!({"_meta":{"watane":usage}});
                    if let Ok(bytes) = serde_json::to_vec(&value) {
                        if send_item!(bytes) {
                            return;
                        }
                    }
                }
            }
        }
    }));
    if let Some(attachment) = hosted {
        sessions::Attachment {
            reader: attachment.reader,
            body: attachment.body,
        }
    } else {
        sessions::Attachment {
            reader: 0,
            body: reader,
        }
    }
}

impl owner_reader::Guest for Export {
    async fn attach(session: String, after: u64, caps: String) -> sessions::Attachment {
        attach_owner(session, after, caps).await
    }
}

impl sessions::Guest for Export {
    async fn tool_identity(session: String) -> Result<String, sessions::Error> {
        run_client(|k| k.tool_identity(&me(), &session)).map_err(map::error)
    }
    async fn start(
        key: String,
        profile: String,
        overlay: String,
        input: String,
    ) -> Result<String, sessions::Error> {
        run_client(|k| k.start(&me(), &key, &profile, &overlay, &input))
            .map(|c| c.value)
            .map_err(map::error)
    }
    async fn start_in_folder(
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

    async fn role_turn(
        key: String,
        profile: String,
        text: String,
    ) -> Result<sessions::RoleAnswer, sessions::RoleError> {
        let owner = me();
        let begin = run_client(|k| k.role_turn_begin_step(&owner, &key, &profile, &text))
            .map_err(map::role_step_error)?
            .map_err(map::role_failure)?;
        match begin {
            agent_kernel::RoleBegin::Replay(result) => {
                result.map(map::role_answer).map_err(map::role_failure)
            }
            agent_kernel::RoleBegin::Pending { session, turn, .. } => {
                let claim = run_client(|k| k.role_drive_begin(&owner, &session));
                let result = match claim {
                    Ok(intent) => {
                        if intent.turn != turn {
                            return Err(sessions::RoleError::Failed(
                                "role turn claim changed".into(),
                            ));
                        }
                        let driven = match role_live_begin(&owner, &key, &session, turn) {
                            Ok(()) => drive_intent(&owner, &intent).await,
                            Err(error) => {
                                finish_drive(
                                    &owner,
                                    &session,
                                    turn,
                                    DriveOutcome::Failed(format!("{error:?}")),
                                );
                                Err(error)
                            }
                        };
                        let result = match driven {
                            Ok(()) => {
                                run_client(|k| Ok(k.role_turn_final_text(&owner, &session, turn)))
                                    .map_err(map::role_step_error)?
                            }
                            Err(error) => Err(map::role_drive_error(error)),
                        };
                        let finished = run_client(|k| {
                            k.role_turn_finish_step(&owner, &key, &session, turn, result)
                        });
                        if finished.is_ok() {
                            role_live_finish(&session);
                        }
                        return finished
                            .map_err(map::role_step_error)?
                            .map(map::role_answer)
                            .map_err(map::role_failure);
                    }
                    Err(KernelError::Busy(_)) => {
                        // Another invocation owns the pending key's drive. Wait for its
                        // same-step terminal result without claiming another provider call.
                        loop {
                            let replay = run_client(|k| {
                                k.role_turn_begin_step(&owner, &key, &profile, &text)
                            })
                            .map_err(map::role_step_error)?
                            .map_err(map::role_failure)?;
                            if let agent_kernel::RoleBegin::Replay(result) = replay {
                                return result.map(map::role_answer).map_err(map::role_failure);
                            }
                            let delay = monotonic_clock::wait_for(50_000_000);
                            let cancelled = caller::on_cancel();
                            pin_mut!(delay, cancelled);
                            if matches!(select(delay, cancelled).await, Either::Right(_)) {
                                return Err(sessions::RoleError::Failed(
                                    "cancelled: caller dropped role turn".into(),
                                ));
                            }
                        }
                    }
                    Err(KernelError::Capacity(reason)) => {
                        Err(agent_kernel::RoleFailure::Unavailable(reason))
                    }
                    Err(error) => Err(map::role_drive_error(map::error(error))),
                };
                run_client(|k| k.role_turn_finish_step(&owner, &key, &session, turn, result))
                    .map_err(map::role_step_error)?
                    .map(map::role_answer)
                    .map_err(map::role_failure)
            }
        }
    }

    async fn drive(session: String) -> Result<(), sessions::Error> {
        drive_session(&me(), &session).await
    }

    /// 9.1, 9.2: by profile name, as `start` would check it.
    async fn check(profile: String, overlay: String) -> Vec<sessions::Refusal> {
        run_client(|k| Ok(k.check_named(&me(), &profile, &overlay)))
            .unwrap_or_default()
            .into_iter()
            .map(map::refusal)
            .collect()
    }
    async fn profiles() -> Vec<sessions::ProfileInfo> {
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
    async fn attach(
        session: String,
        after: u64,
        caps: String,
    ) -> wit_bindgen::rt::async_support::StreamReader<Vec<u8>> {
        attach_owner(session, after, caps).await.body
    }
    async fn read(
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
    async fn say(session: String, key: String, input: String) -> Result<u64, sessions::Error> {
        run_client(|k| k.say(&me(), &session, &key, &input))
            .map(|c| c.value)
            .map_err(map::error)
    }
    async fn answer(
        session: String,
        key: String,
        ask: String,
        decision: String,
    ) -> Result<(), sessions::Error> {
        run_client(|k| k.answer(&me(), &session, &key, &ask, &decision))
            .map(|_| ())
            .map_err(map::error)
    }
    async fn interrupt(
        session: String,
        replacement: Option<String>,
    ) -> Result<(), sessions::Error> {
        let owner = me();
        let turn = run_client(|k| k.interrupt_preflight(&owner, &session, replacement.as_deref()))
            .map_err(map::error)?;
        let provider = if let Some(turn) = turn {
            LIVE_CLAUDE.with(|live| {
                let mut live = live.borrow_mut();
                match live.get_mut(&session) {
                    Some(p) if p.owner == owner && p.turn == turn && p.stopping => Err(
                        sessions::Error::Backend("Stop is already in progress".into()),
                    ),
                    Some(p) if p.owner == owner && p.turn == turn && !p.interrupted => {
                        p.stopping = true;
                        Ok(Some(p.provider.clone()))
                    }
                    _ => Ok(None),
                }
            })?
        } else {
            None
        };
        let _pending = provider.as_ref().map(|id| StopPending {
            session: session.clone(),
            provider: id.clone(),
        });
        if let Some(id) = provider.as_ref() {
            // Host 19.3 writes the control request in this awaited operation. Do it while
            // the drive still owns its event reader; committing Idle first can close that
            // resource before a detached interrupt reaches Claude. An unacknowledged or
            // failed write cannot hold Stop past its two-second budget (17, AGT-F-60).
            let write = Box::pin(provider::interrupt(id.clone()));
            let limit = monotonic_clock::wait_for(1_500_000_000);
            pin_mut!(limit);
            if let Either::Right((_, pending_write)) = select(write, limit).await {
                drop(spawn_local(async move {
                    let _ = pending_write.await;
                }));
            }
            LIVE_CLAUDE.with(|live| {
                if let Some(p) = live.borrow_mut().get_mut(&session) {
                    if p.provider == *id {
                        p.interrupted = true;
                    }
                }
            });
        }
        run_client(|k| k.interrupt(&owner, &session, replacement.as_deref()))
            .map(|_| ())
            .map_err(map::error)
    }
    async fn cancel(session: String) {
        let _ = run_client(|k| k.cancel(&me(), &session));
    }
    async fn list(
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
    async fn rename(session: String, title: String) -> Result<(), sessions::Error> {
        run_client(|k| k.rename(&me(), &session, &title)).map_err(map::error)
    }
    async fn delete(session: String) -> Result<(), sessions::Error> {
        run_client(|k| k.delete(&me(), &session)).map_err(map::error)?;
        LIVE_OPENAI_TOOLS.with(|live| {
            live.borrow_mut().remove(&session);
        });
        Ok(())
    }
    async fn queued(session: String) -> Result<Vec<sessions::QueuedInput>, sessions::Error> {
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
    async fn unqueue(session: String, n: u64) -> Result<(), sessions::Error> {
        run_client(|k| k.unqueue(&me(), &session, n))
            .map(|_| ())
            .map_err(map::error)
    }
    async fn take_back(session: String, allow: String) -> Result<(), sessions::Error> {
        run_client(|k| k.take_back(&me(), &session, &allow))
            .map(|_| ())
            .map_err(map::error)
    }
}

/// 2.3 `manage`: each function is the crate's, with `caller.identity()` as the caller (9.10).
impl manage::Guest for Export {
    async fn open() -> Result<String, sessions::Error> {
        run_access(|k| k.manage_open(&me()))
            .await
            .map_err(map::error)
    }
    async fn close() -> Result<(), sessions::Error> {
        run(|k| k.manage_close(&me())).map_err(map::error)
    }
    async fn profiles(
        after: Option<String>,
        max: u32,
    ) -> Result<Vec<manage::StoredProfile>, sessions::Error> {
        run(|k| k.manage_profiles(&me(), after.as_deref(), max))
            .map(|v| v.into_iter().map(map::stored_profile).collect())
            .map_err(map::error)
    }
    async fn profile(name: String) -> Result<String, sessions::Error> {
        run(|k| k.manage_profile(&me(), &name)).map_err(map::error)
    }
    async fn put_profile(name: String, profile: String) -> Result<String, sessions::Error> {
        run_access(|k| k.manage_put_profile(&me(), &name, &profile))
            .await
            .map_err(map::error)
    }
    async fn delete_profile(name: String) -> Result<(), sessions::Error> {
        run_access(|k| k.manage_delete_profile(&me(), &name))
            .await
            .map_err(map::error)
    }
    async fn clients(
        after: Option<String>,
        max: u32,
    ) -> Result<Vec<manage::ClientInfo>, sessions::Error> {
        run(|k| k.manage_clients(&me(), after.as_deref(), max))
            .map(|v| v.into_iter().map(map::client_info).collect())
            .map_err(map::error)
    }
    async fn forget(client: String) -> Result<(), sessions::Error> {
        run(|k| k.manage_forget(&me(), &client)).map_err(map::error)
    }
    async fn allow(client: String, profile: String) -> Result<(), sessions::Error> {
        run_access(|k| k.manage_allow(&me(), &client, &profile))
            .await
            .map_err(map::error)
    }
    async fn withdraw(client: String, profile: String) -> Result<u32, sessions::Error> {
        run(|k| k.manage_withdraw(&me(), &client, &profile)).map_err(map::error)
    }
    async fn offers(after: u32, max: u32) -> Result<Vec<manage::OfferInfo>, sessions::Error> {
        run_offers(|k| k.manage_offers(&me(), after, max))
            .await
            .map(|v| v.into_iter().map(map::offer_info).collect())
            .map_err(map::error)
    }
    async fn offer_text(offer: String, digest: String) -> Result<String, sessions::Error> {
        run_offers(|k| k.manage_offer_text(&me(), &offer, &digest))
            .await
            .map_err(map::error)
    }
    async fn adopt(offer: String, digest: String, as_: String) -> Result<String, sessions::Error> {
        let offered = collect_offers().await.map_err(map::error)?;
        run_access_with_offers(|k| k.manage_adopt(&me(), &offer, &digest, &as_), offered)
            .await
            .map_err(map::error)
    }
}

impl skill_manage::Guest for Export {
    async fn adopted_skills(
        after: Option<String>,
        max: u32,
    ) -> Result<Vec<skill_manage::StoredSkill>, sessions::Error> {
        run(|k| k.adopted_skills(&me(), after.as_deref(), max))
            .map(|v| v.into_iter().map(map::stored_skill).collect())
            .map_err(map::error)
    }
    async fn skill_offers(
        after: u32,
        max: u32,
    ) -> Result<Vec<skill_manage::SkillOfferInfo>, sessions::Error> {
        run_skills(|k| k.manage_skill_offers(&me(), after, max))
            .await
            .map(|v| v.into_iter().map(map::skill_offer_info).collect())
            .map_err(map::error)
    }
    async fn skill_offer_text(
        offer: String,
        digest: String,
    ) -> Result<skill_manage::OfferedSkill, sessions::Error> {
        run_skills(|k| k.manage_skill_offer_text(&me(), &offer, &digest))
            .await
            .map(map::offered_skill)
            .map_err(map::error)
    }
    async fn adopt_skill(
        offer: String,
        digest: String,
        as_: String,
    ) -> Result<String, sessions::Error> {
        let offered = collect_skills().await.map_err(map::error)?;
        run_access_with_collections(
            |k| k.manage_adopt_skill(&me(), &offer, &digest, &as_),
            Vec::new(),
            offered,
        )
        .await
        .map_err(map::error)
    }
    async fn delete_skill(name: String) -> Result<(), sessions::Error> {
        run_access(|k| k.manage_delete_skill(&me(), &name))
            .await
            .map_err(map::error)
    }
}

impl timer_sink::Guest for Export {
    async fn fired(id: String) {
        if id.starts_with("page-drive-watch/") {
            page_drive_timer_fired(&id);
            return;
        }
        if id.starts_with("role-watch/") {
            role_timer_fired(&id);
            return;
        }
        let _ = run(|k| Ok(k.timer(&id)));
    }
}
