wit_bindgen::generate!({ world: "mock", path: "../wit", generate_all });

use exports::mods::agent::script::Guest as ScriptGuest;
use exports::mods::agent::sessions::{
    Attachment, Error, Guest, Page, ProfileInfo, QueuedInput, Refusal, RoleAnswer, RoleError,
    SessionInfo,
};
#[cfg(test)]
use fake::{caller, state};
use serde::{Deserialize, Serialize};
#[cfg(any(test, not(target_arch = "wasm32")))]
use std::future::Future;
use std::{
    cell::RefCell,
    collections::VecDeque,
    future::poll_fn,
    rc::Rc,
    task::{Poll, Waker},
};
#[cfg(not(test))]
use wasi::clocks::monotonic_clock;
#[cfg(all(target_arch = "wasm32", not(test)))]
use watane::host::timers;
#[cfg(not(test))]
use watane::host::{caller, state};
use wit_bindgen::rt::async_support::spawn_local;

#[derive(Default, Serialize, Deserialize)]
struct Data {
    scripts: Vec<Script>,
    #[serde(default)]
    allowed: Vec<Allowed>,
    #[serde(default)]
    holds: Vec<Hold>,
    #[serde(default)]
    pending: Vec<PendingRole>,
    sessions: Vec<Session>,
    #[serde(default)]
    keys: Vec<Kept>,
    next: u64,
}
#[derive(Clone, Serialize, Deserialize)]
struct Allowed {
    client: String,
    profile: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Hold {
    profile: String,
    subject: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct PendingRole {
    id: String,
    owner: String,
    key: String,
    beat_ms: u64,
}
#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    owner: String,
    key: String,
    call: String,
    session: Option<String>,
    value: String,
}
#[derive(Serialize, Deserialize)]
struct RoleAnswerWire {
    session: String,
    turn: u64,
    answer: String,
}
#[derive(Serialize, Deserialize)]
enum RoleKeptWire {
    Ok(RoleAnswerWire),
    Err(RoleFailureWire),
}
#[derive(Serialize, Deserialize)]
enum RoleFailureWire {
    NotAllowed(String),
    Refused(String),
    Unavailable(String),
    Failed(String),
    Unreadable(String),
}
impl RoleFailureWire {
    fn from_error(error: &RoleError) -> Self {
        match error {
            RoleError::NotAllowed(s) => Self::NotAllowed(s.clone()),
            RoleError::Refused(s) => Self::Refused(s.clone()),
            RoleError::Unavailable(s) => Self::Unavailable(s.clone()),
            RoleError::Failed(s) => Self::Failed(s.clone()),
            RoleError::Unreadable(s) => Self::Unreadable(s.clone()),
        }
    }
    fn into_error(self) -> RoleError {
        match self {
            Self::NotAllowed(s) => RoleError::NotAllowed(s),
            Self::Refused(s) => RoleError::Refused(s),
            Self::Unavailable(s) => RoleError::Unavailable(s),
            Self::Failed(s) => RoleError::Failed(s),
            Self::Unreadable(s) => RoleError::Unreadable(s),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Script {
    profile: String,
    subject: String,
    answer: String,
    failed: bool,
    #[serde(default)]
    outage: bool,
}
#[derive(Clone, Serialize, Deserialize)]
struct Session {
    id: String,
    owner: String,
    profile: String,
    title: String,
    entries: Vec<String>,
    turn: String,
    updated: u64,
}

fn load() -> Data {
    state::get("mock")
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn save(d: &Data) -> Result<(), state::StateError> {
    state::put("mock", &serde_json::to_vec(d).unwrap())
}
#[derive(Debug)]
enum UpdateError<E> {
    Change(E),
    Conflict,
    Refused,
}

// Every attempt reads a new transaction snapshot and reapplies the mutation.
// In particular, a completed awaited turn cannot write its old copy of `mock`.
fn update_maybe<R, E>(
    mut change: impl FnMut(&mut Data) -> Result<(R, bool), E>,
) -> Result<R, UpdateError<E>> {
    for _ in 0..8 {
        let mut d = load();
        let (result, changed) = change(&mut d).map_err(UpdateError::Change)?;
        if !changed {
            return Ok(result);
        }
        match save(&d) {
            Ok(()) => {}
            Err(state::StateError::Conflict) => continue,
            Err(_) => return Err(UpdateError::Refused),
        }
        match state::commit() {
            Ok(()) => return Ok(result),
            Err(state::StateError::Conflict) => continue,
            Err(_) => return Err(UpdateError::Refused),
        }
    }
    Err(UpdateError::Conflict)
}
fn update<R, E>(mut change: impl FnMut(&mut Data) -> Result<R, E>) -> Result<R, UpdateError<E>> {
    update_maybe(|d| change(d).map(|result| (result, true)))
}
fn script_update_error(error: UpdateError<String>) -> String {
    match error {
        UpdateError::Change(message) => message,
        UpdateError::Conflict => "state: retry limit".into(),
        UpdateError::Refused => "state: commit refused".into(),
    }
}
fn session_update_error(error: UpdateError<Error>) -> Error {
    match error {
        UpdateError::Change(error) => error,
        UpdateError::Conflict => Error::Backend("state: retry limit".into()),
        UpdateError::Refused => Error::Backend("state: commit refused".into()),
    }
}
fn refusal(field: &str, reason: &str) -> Error {
    Error::Refused(vec![Refusal {
        field: field.into(),
        backend: "mock".into(),
        model: String::new(),
        reason: reason.into(),
    }])
}
fn owner() -> String {
    caller::identity().expect("mock caller identity")
}
fn permitted(d: &Data, who: &str, profile: &str) -> bool {
    !d.allowed.iter().any(|a| a.profile == profile)
        || d.allowed
            .iter()
            .any(|a| a.profile == profile && a.client == who)
}
fn held(d: &Data, profile: &str, subject: &str) -> bool {
    d.holds
        .iter()
        .any(|h| h.profile == profile && h.subject == subject)
}

/// Called from a fresh timer task, never from the cancelled role task.
#[cfg(any(test, target_arch = "wasm32"))]
fn settle_stale_role(d: &mut Data, id: &str, now_ms: u64) -> bool {
    let Some(pos) = d.pending.iter().position(|p| p.id == id) else {
        return false;
    };
    if now_ms.saturating_sub(d.pending[pos].beat_ms) < 2_000 {
        return false;
    }
    let pending = d.pending.remove(pos);
    if let Some(s) = d
        .sessions
        .iter_mut()
        .find(|s| s.id == id && s.owner == pending.owner)
    {
        if serde_json::from_str::<serde_json::Value>(&s.turn)
            .is_ok_and(|turn| turn["state"] == "running")
        {
            let turn = serde_json::json!({"state":"idle","stop":{"kind":"interrupted","error":"caller dropped role turn"}});
            s.turn = turn.to_string();
            entry(s, "turn", turn);
        }
    }
    if kept(d, &pending.owner, &pending.key).is_none() {
        d.keys.push(Kept {
            owner: pending.owner,
            key: pending.key,
            call: "role-turn".into(),
            session: Some(id.into()),
            value: serde_json::to_string(&RoleKeptWire::Err(RoleFailureWire::Failed(
                "cancelled: caller dropped role turn".into(),
            )))
            .unwrap(),
        });
    }
    true
}
fn get_for<'a>(d: &'a Data, id: &str, who: &str) -> Result<&'a Session, Error> {
    let s = d
        .sessions
        .iter()
        .find(|s| s.id == id)
        .ok_or(Error::UnknownSession)?;
    if s.owner != who {
        return Err(Error::NotOwner);
    }
    Ok(s)
}
fn get<'a>(d: &'a Data, id: &str) -> Result<&'a Session, Error> {
    get_for(d, id, &owner())
}
fn get_mut<'a>(d: &'a mut Data, id: &str) -> Result<&'a mut Session, Error> {
    let s = d
        .sessions
        .iter_mut()
        .find(|s| s.id == id)
        .ok_or(Error::UnknownSession)?;
    if s.owner != owner() {
        return Err(Error::NotOwner);
    }
    Ok(s)
}
fn entry(s: &mut Session, kind: &str, body: serde_json::Value) {
    let i = s.entries.len() as u64 + 1;
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    s.entries
        .push(serde_json::json!({"v":1,"i":i,"kind":kind,"at":at,"body":body}).to_string());
    s.updated = at;
}
#[cfg(all(target_arch = "wasm32", not(test)))]
fn clock_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
fn answer(d: &Data, profile: &str, subject: &str) -> Result<Script, Error> {
    if !d.scripts.iter().any(|s| s.profile == profile) {
        return Err(refusal("profile", "no installed role"));
    }
    d.scripts
        .iter()
        .find(|s| s.profile == profile && s.subject == subject)
        .cloned()
        .ok_or_else(|| refusal("input", "no installed answer for role and subject"))
}
fn kept<'a>(d: &'a Data, who: &str, key: &str) -> Option<&'a Kept> {
    d.keys.iter().find(|k| k.owner == who && k.key == key)
}
fn key_used() -> Error {
    refusal("key", "this key was used by another call")
}
fn deleted_role_failure(d: &Data, who: &str, key: &str, id: &str) -> Option<RoleError> {
    let item = kept(d, who, key)?;
    if item.call != "role-turn" || item.session.as_deref() != Some(id) {
        return None;
    }
    let RoleKeptWire::Err(failure) = serde_json::from_str(&item.value).ok()? else {
        return None;
    };
    Some(failure.into_error())
}
fn role_replay(d: &Data, who: &str, key: &str) -> Option<Result<RoleAnswer, RoleError>> {
    let k = kept(d, who, key)?;
    Some(if k.call == "role-turn" {
        match serde_json::from_str::<RoleKeptWire>(&k.value) {
            Ok(RoleKeptWire::Ok(v)) => Ok(RoleAnswer {
                session: v.session,
                turn: v.turn,
                answer: v.answer,
            }),
            Ok(RoleKeptWire::Err(error)) => Err(error.into_error()),
            Err(_) => Err(RoleError::Failed(
                "stored-result: unreadable key record".into(),
            )),
        }
    } else {
        Err(RoleError::Refused(
            "key-used: key belongs to another call".into(),
        ))
    })
}

fn run(s: &mut Session, script: &Script) {
    let content: serde_json::Value =
        serde_json::from_str(&script.answer).unwrap_or(serde_json::json!([]));
    entry(
        s,
        "message",
        serde_json::json!({"role":"agent","content":content}),
    );
    let stop = if script.failed {
        serde_json::json!({"kind":"failed","error":"scripted"})
    } else {
        serde_json::json!({"kind":"completed"})
    };
    let turn = serde_json::json!({"state":"idle","stop":stop});
    s.turn = turn.to_string();
    entry(s, "turn", turn);
}
/// What the kernel's `start_turn` writes: the user message, then a running turn. Content that is
/// not a JSON array becomes one text block of the raw input, as the kernel's `user_content` does.
fn user_turn(s: &mut Session, input: &str) {
    let content = match serde_json::from_str::<serde_json::Value>(input) {
        Ok(blocks @ serde_json::Value::Array(_)) => blocks,
        _ => serde_json::json!([{"type": "text", "text": input}]),
    };
    entry(
        s,
        "message",
        serde_json::json!({"role":"user","content":content}),
    );
    let running = serde_json::json!({"state":"running","since":s.updated});
    s.turn = running.to_string();
    entry(s, "turn", running);
}
const REPLAY_ENTRIES: usize = 128;
const REPLAY_BYTES: usize = 2 * 1024 * 1024;
fn watane_item(item: serde_json::Value) -> Vec<u8> {
    serde_json::json!({"_meta":{"watane":item}})
        .to_string()
        .into_bytes()
}
fn wire_entry(e: &str) -> Vec<u8> {
    let entry: serde_json::Value = serde_json::from_str(e).unwrap();
    watane_item(serde_json::json!({"type":"entry","entry":entry}))
}
fn stream_error(e: &Error) -> (&'static str, String) {
    match e {
        Error::NotOwner => ("not-owner", "session belongs to another caller".into()),
        Error::UnknownSession => ("unknown-session", "session was not found".into()),
        _ => ("backend", format!("{e:?}")),
    }
}
fn attachment_items(session: &str, after: u64) -> Vec<Vec<u8>> {
    let d = load();
    match get(&d, session) {
        Err(e) => {
            let (code, message) = stream_error(&e);
            vec![watane_item(
                serde_json::json!({"type":"error","code":code,"message":message}),
            )]
        }
        Ok(s) => {
            let replay = s.entries.iter().skip(after as usize).collect::<Vec<_>>();
            if replay.len() > REPLAY_ENTRIES
                || replay.iter().map(|e| e.len()).sum::<usize>() > REPLAY_BYTES
            {
                return vec![watane_item(serde_json::json!({
                    "type":"error", "code":"behind",
                    "message":"Read pages before attaching", "through":s.entries.len()
                }))];
            }
            let mut out: Vec<Vec<u8>> = s
                .entries
                .iter()
                .skip(after as usize)
                .map(|e| wire_entry(e))
                .collect();
            out.push(watane_item(
                serde_json::json!({"type":"synced","through":s.entries.len()}),
            ));
            out
        }
    }
}
#[derive(Default)]
struct LiveQueue {
    items: VecDeque<Vec<u8>>,
    waker: Option<Waker>,
    closed: bool,
}
thread_local! { static LIVE: RefCell<Vec<(String, Rc<RefCell<LiveQueue>>)>> = const { RefCell::new(Vec::new()) }; }
thread_local! { static HOLD_WAITERS: RefCell<Vec<(String, Waker)>> = const { RefCell::new(Vec::new()) }; }
fn wake_holds() {
    HOLD_WAITERS.with(|waiters| {
        for (_, waker) in std::mem::take(&mut *waiters.borrow_mut()) {
            waker.wake();
        }
    });
}
fn remove_waiter(id: &str) {
    HOLD_WAITERS.with(|waiters| waiters.borrow_mut().retain(|(session, _)| session != id));
}
fn wake(queue: &Rc<RefCell<LiveQueue>>) {
    if let Some(w) = queue.borrow_mut().waker.take() {
        w.wake();
    }
}
fn emit_live(session: &str, entries: &[String]) {
    LIVE.with(|live| {
        if let Some((_, q)) = live.borrow().iter().find(|(id, _)| id == session) {
            q.borrow_mut()
                .items
                .extend(entries.iter().map(|e| wire_entry(e)));
            wake(q);
        }
    });
}
fn close_live(session: &str) {
    LIVE.with(|live| {
        let pos = live.borrow().iter().position(|(id, _)| id == session);
        if let Some(pos) = pos {
            let (_, q) = live.borrow_mut().remove(pos);
            q.borrow_mut().closed = true;
            wake(&q);
        }
    });
}
#[cfg(test)]
async fn next_live(queue: &Rc<RefCell<LiveQueue>>) -> Option<Vec<u8>> {
    poll_fn(|cx| {
        let mut q = queue.borrow_mut();
        if let Some(item) = q.items.pop_front() {
            Poll::Ready(Some(item))
        } else if q.closed {
            Poll::Ready(None)
        } else {
            q.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await
}
fn info(s: &Session) -> SessionInfo {
    SessionInfo {
        id: s.id.clone(),
        title: s.title.clone(),
        profile: s.profile.clone(),
        backend: "mock".into(),
        workspace: None,
        turn: s.turn.clone(),
        updated: s.updated,
    }
}
fn page(s: &Session, after: u64, before: Option<u64>, max: u32) -> Result<Page, Error> {
    if max == 0 {
        return Err(refusal("max", "must be at least one"));
    }
    let entries: Vec<String> = s
        .entries
        .iter()
        .enumerate()
        .filter(|(i, _)| (*i as u64 + 1) > after && before.is_none_or(|b| (*i as u64 + 1) < b))
        .take(max.min(256) as usize)
        .map(|(_, x)| x.clone())
        .collect();
    let last = s.entries.len() as u64;
    Ok(Page { entries, last })
}

struct Mock;
struct RoleCancel {
    id: String,
    #[cfg(any(test, not(target_arch = "wasm32")))]
    who: String,
    #[cfg(any(test, not(target_arch = "wasm32")))]
    key: String,
    active: bool,
}
impl Drop for RoleCancel {
    fn drop(&mut self) {
        remove_waiter(&self.id);
        if !self.active {
            return;
        }
        // A cancelled Watane call has lost storage authority. Its pre-armed
        // timer settles the turn from a fresh call frame instead.
        #[cfg(all(target_arch = "wasm32", not(test)))]
        return;
        #[cfg(any(test, not(target_arch = "wasm32")))]
        {
            if caller::cancelled() {
                return;
            }
            let _ = update(|d| {
                if let Some(s) = d
                    .sessions
                    .iter_mut()
                    .find(|s| s.id == self.id && s.owner == self.who)
                {
                    let turn = serde_json::json!({"state":"idle","stop":{"kind":"interrupted","error":"caller dropped role turn"}});
                    s.turn = turn.to_string();
                    entry(s, "turn", turn);
                }
                if kept(d, &self.who, &self.key).is_none() {
                    d.keys.push(Kept {
                        owner: self.who.clone(),
                        key: self.key.clone(),
                        call: "role-turn".into(),
                        session: Some(self.id.clone()),
                        value: serde_json::to_string(&RoleKeptWire::Err(RoleFailureWire::Failed(
                            "cancelled: caller dropped role turn".into(),
                        )))
                        .unwrap(),
                    });
                }
                Ok::<_, ()>(())
            });
        }
    }
}
#[cfg(target_arch = "wasm32")]
export!(Mock);
#[cfg(all(target_arch = "wasm32", not(test)))]
impl exports::watane::host::timer_sink::Guest for Mock {
    async fn fired(id: String) {
        let settled = update_maybe(|d| {
            if !d.pending.iter().any(|p| p.id == id) {
                return Ok::<(Option<bool>, bool), ()>((None, false));
            }
            let did_settle = settle_stale_role(d, &id, clock_ms());
            Ok((Some(did_settle), did_settle))
        });
        if matches!(settled, Ok(Some(false)) | Err(_)) {
            let _ = timers::after(&id, 1_000);
        }
    }
}
#[cfg(all(target_arch = "wasm32", test))]
impl exports::watane::host::timer_sink::Guest for Mock {
    async fn fired(_id: String) {}
}
impl ScriptGuest for Mock {
    fn install(
        profile: String,
        subject: String,
        answer: String,
        failed: bool,
    ) -> Result<(), String> {
        if owner() != "page" {
            return Err("only the mock page installs scripts".into());
        }
        if profile.is_empty() {
            return Err("role must not be empty".into());
        }
        if profile.len() > 64 || subject.len() > 65536 || answer.len() > 262144 {
            return Err("invalid script size".into());
        }
        if !matches!(
            serde_json::from_str::<serde_json::Value>(&answer),
            Ok(serde_json::Value::Array(_))
        ) {
            return Err("answer must be ACP content blocks".into());
        }
        update(|d| {
            d.scripts
                .retain(|s| s.profile != profile || s.subject != subject);
            d.scripts.push(Script {
                profile: profile.clone(),
                subject: subject.clone(),
                answer: answer.clone(),
                failed,
                outage: false,
            });
            Ok(())
        })
        .map_err(script_update_error)
    }
    fn allow(client: String, profile: String) -> Result<(), String> {
        if owner() != "page" {
            return Err("only the mock page allows clients".into());
        }
        if client.is_empty() || client.len() > 256 {
            return Err("invalid client identity".into());
        }
        update_maybe(|d| {
            if !d.scripts.iter().any(|s| s.profile == profile) {
                return Err("no installed role".into());
            }
            let already_allowed = d
                .allowed
                .iter()
                .any(|a| a.client == client && a.profile == profile);
            if !already_allowed {
                d.allowed.push(Allowed {
                    client: client.clone(),
                    profile: profile.clone(),
                });
            }
            Ok(((), !already_allowed))
        })
        .map_err(script_update_error)
    }
    fn outage(profile: String, subject: String) -> Result<(), String> {
        if owner() != "page" {
            return Err("only the mock page scripts outages".into());
        }
        update(|d| {
            if !d.scripts.iter().any(|s| s.profile == profile) {
                return Err("no installed role".into());
            }
            if subject.len() > 65536 {
                return Err("invalid subject size".into());
            }
            d.scripts
                .retain(|s| s.profile != profile || s.subject != subject);
            d.scripts.push(Script {
                profile: profile.clone(),
                subject: subject.clone(),
                answer: "[]".into(),
                failed: false,
                outage: true,
            });
            Ok(())
        })
        .map_err(script_update_error)
    }
    fn hold(profile: String, subject: String) -> Result<(), String> {
        if owner() != "page" {
            return Err("only the mock page holds scripts".into());
        }
        update(|d| {
            if !d.scripts.iter().any(|s| s.profile == profile) {
                return Err("no installed role".into());
            }
            if subject.len() > 65536 {
                return Err("invalid subject size".into());
            }
            if !d
                .scripts
                .iter()
                .any(|s| s.profile == profile && s.subject == subject)
            {
                d.scripts.push(Script {
                    profile: profile.clone(),
                    subject: subject.clone(),
                    answer: "[]".into(),
                    failed: false,
                    outage: false,
                });
            }
            if !held(d, &profile, &subject) {
                d.holds.push(Hold {
                    profile: profile.clone(),
                    subject: subject.clone(),
                });
            }
            Ok(())
        })
        .map_err(script_update_error)
    }
    fn release(profile: String, subject: String) -> Result<(), String> {
        if owner() != "page" {
            return Err("only the mock page releases scripts".into());
        }
        update(|d| {
            d.holds
                .retain(|h| h.profile != profile || h.subject != subject);
            Ok(())
        })
        .map_err(script_update_error)?;
        wake_holds();
        Ok(())
    }
    fn clear() -> Result<(), String> {
        if owner() != "page" {
            return Err("only the mock page clears scripts".into());
        }
        let ids = update(|d| {
            let ids = d.sessions.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
            *d = Data::default();
            Ok(ids)
        })
        .map_err(script_update_error)?;
        for id in ids {
            close_live(&id);
        }
        wake_holds();
        Ok(())
    }
}
async fn attach_owner(session: String, after: u64, caps: String) -> Attachment {
    // The contract runner collects streams to EOF. This explicit test control
    // leaves the normal attachment live for served C5 clients.
    let snapshot_only = serde_json::from_str::<serde_json::Value>(&caps)
        .is_ok_and(|value| value["snapshot"] == true);
    let items = attachment_items(&session, after);
    let through = items
        .last()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok())
        .and_then(|v| {
            (v["_meta"]["watane"]["type"] == "synced")
                .then(|| v["_meta"]["watane"]["through"].as_u64())
                .flatten()
        });
    let valid = through.is_some();
    let queue = Rc::new(RefCell::new(LiveQueue::default()));
    if valid && !snapshot_only {
        close_live(&session);
        LIVE.with(|live| {
            live.borrow_mut().push((session.clone(), queue.clone()));
        });
    } else {
        queue.borrow_mut().closed = true;
    }
    let (mut writer, reader) = wit_stream::new();
    drop(spawn_local(async move {
        for item in items {
            if writer.write_one(item).await.is_some() {
                return;
            }
        }
        if snapshot_only {
            return;
        }
        // A Watane call has its own Wasm instance. A later `say` therefore cannot
        // wake this instance's local queue. The async export keeps its call frame
        // after returning the stream; commit renews its state read snapshot.
        #[cfg(not(test))]
        if let Some(mut cursor) = through {
            loop {
                monotonic_clock::wait_for(50_000_000).await;
                if caller::cancelled() {
                    break;
                }
                match state::commit() {
                    Ok(()) | Err(state::StateError::Conflict) => {}
                    Err(_) => break,
                }
                let data = load();
                let Some(record) = data.sessions.iter().find(|s| s.id == session) else {
                    break;
                };
                let next = record.entries.len() as u64;
                for entry in record.entries.iter().skip(cursor as usize) {
                    if writer.write_one(wire_entry(entry)).await.is_some() {
                        return;
                    }
                }
                cursor = next;
            }
        }
        #[cfg(test)]
        while let Some(item) = next_live(&queue).await {
            if writer.write_one(item).await.is_some() {
                break;
            }
        }
        LIVE.with(|live| {
            let mut live = live.borrow_mut();
            if let Some(pos) = live
                .iter()
                .position(|(id, active)| id == &session && Rc::ptr_eq(active, &queue))
            {
                live.remove(pos);
            }
        });
    }));
    Attachment {
        reader: 0,
        body: reader,
    }
}

impl exports::mods::agent::owner_reader::Guest for Mock {
    async fn attach(session: String, after: u64, caps: String) -> Attachment {
        attach_owner(session, after, caps).await
    }
}

impl Guest for Mock {
    async fn role_turn(
        key: String,
        profile: String,
        text: String,
    ) -> Result<RoleAnswer, RoleError> {
        let who = owner();
        if key.len() > 256 {
            return Err(RoleError::Refused(
                "too-large: key or input exceeds limit".into(),
            ));
        }
        let input = serde_json::json!([{"type":"text","text":text}]).to_string();
        if input.len() > 262_144 {
            return Err(RoleError::Refused(
                "serialized ACP text block exceeds 256 KiB".into(),
            ));
        }
        if let Some(replay) = role_replay(&load(), &who, &key) {
            return replay;
        }
        if who == "host" {
            return Err(RoleError::NotAllowed(
                "caller: host cannot request a role turn".into(),
            ));
        }
        let started = update_maybe(|d| {
            if kept(d, &who, &key).is_some() {
                return Ok((None, false));
            }
            if !permitted(d, &who, &profile) {
                return Err(RoleError::NotAllowed(
                    "profile: caller is not pinned to this role".into(),
                ));
            }
            let script = answer(d, &profile, &text).map_err(|_| {
                RoleError::Refused(
                    "script-missing: no installed answer for role and subject".into(),
                )
            })?;
            if d.sessions.iter().filter(|s| s.owner == who).count() >= 64 {
                return Err(RoleError::Unavailable(
                    "session-limit: 64 stored sessions per owner; delete a session to free a slot"
                        .into(),
                ));
            }
            if script.outage {
                return Err(RoleError::Unavailable("backend: scripted outage".into()));
            }
            d.next += 1;
            let id = format!("mock-{}", d.next);
            let mut s = Session {
                id: id.clone(),
                owner: who.clone(),
                profile: profile.clone(),
                title: String::new(),
                entries: vec![],
                turn: String::new(),
                updated: 0,
            };
            user_turn(&mut s, &text);
            d.sessions.push(s);
            let is_held = held(d, &profile, &text);
            if is_held {
                d.pending.push(PendingRole {
                    id: id.clone(),
                    owner: who.clone(),
                    key: key.clone(),
                    beat_ms: {
                        #[cfg(all(target_arch = "wasm32", not(test)))]
                        {
                            clock_ms()
                        }
                        #[cfg(any(test, not(target_arch = "wasm32")))]
                        {
                            0
                        }
                    },
                });
            }
            Ok((Some((id, script, is_held)), true))
        })
        .map_err(|error| match error {
            UpdateError::Change(error) => error,
            UpdateError::Conflict => RoleError::Unavailable("state: retry limit".into()),
            UpdateError::Refused => {
                RoleError::Unavailable("state: could not commit pending turn".into())
            }
        })?;
        let Some((id, script, is_held)) = started else {
            return role_replay(&load(), &who, &key).unwrap_or_else(|| {
                Err(RoleError::Failed(
                    "stored-result: missing key record".into(),
                ))
            });
        };
        #[cfg(all(target_arch = "wasm32", not(test)))]
        if is_held {
            // The host timer is an effect: arm it once, after the retried
            // state mutation, and commit its registration before awaiting.
            let armed = timers::after(&id, 1_000)
                .map_err(|error| RoleError::Unavailable(format!("timer: {error:?}")))
                .and_then(|_| {
                    state::commit()
                        .map_err(|error| RoleError::Unavailable(format!("timer commit: {error:?}")))
                });
            if let Err(error) = armed {
                let _ = update(|d| {
                    d.pending.retain(|pending| pending.id != id);
                    d.sessions.retain(|session| session.id != id);
                    Ok::<_, ()>(())
                });
                return Err(error);
            }
        }
        let mut guard = RoleCancel {
            id: id.clone(),
            #[cfg(any(test, not(target_arch = "wasm32")))]
            who: who.clone(),
            #[cfg(any(test, not(target_arch = "wasm32")))]
            key: key.clone(),
            active: true,
        };
        let mut yielded = false;
        poll_fn(|cx| {
            if yielded {
                Poll::Ready(())
            } else {
                yielded = true;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        })
        .await;
        #[cfg(any(test, not(target_arch = "wasm32")))]
        if is_held {
            let mut cancelled = Box::pin(caller::on_cancel());
            let dropped = poll_fn(|cx| {
                if !held(&load(), &profile, &text) {
                    return Poll::Ready(false);
                }
                if cancelled.as_mut().poll(cx).is_ready() || caller::cancelled() {
                    return Poll::Ready(true);
                }
                HOLD_WAITERS.with(|waiters| {
                    let mut waiters = waiters.borrow_mut();
                    if let Some((_, waker)) = waiters.iter_mut().find(|(session, _)| session == &id)
                    {
                        *waker = cx.waker().clone();
                    } else {
                        waiters.push((id.clone(), cx.waker().clone()));
                    }
                });
                Poll::Pending
            })
            .await;
            if dropped {
                return Err(RoleError::Failed(
                    "cancelled: caller dropped role turn".into(),
                ));
            }
        }
        #[cfg(all(target_arch = "wasm32", not(test)))]
        if is_held {
            loop {
                monotonic_clock::wait_for(100_000_000).await;
                if caller::cancelled() {
                    return Err(RoleError::Failed(
                        "cancelled: caller dropped role turn".into(),
                    ));
                }
                let waiting = update_maybe(|d| {
                    if !held(d, &profile, &text) {
                        return Ok((false, false));
                    }
                    let Some(p) = d.pending.iter_mut().find(|p| p.id == id) else {
                        return Err(deleted_role_failure(d, &who, &key, &id).unwrap_or_else(
                            || RoleError::Failed("cancelled: pending role expired".into()),
                        ));
                    };
                    p.beat_ms = clock_ms();
                    Ok((true, true))
                })
                .map_err(|error| match error {
                    UpdateError::Change(error) => error,
                    UpdateError::Conflict => RoleError::Unavailable("state: retry limit".into()),
                    UpdateError::Refused => {
                        RoleError::Failed("cancelled: caller dropped role turn".into())
                    }
                })?;
                if !waiting {
                    break;
                }
            }
        }
        if caller::cancelled() {
            return Err(RoleError::Failed(
                "cancelled: caller dropped role turn".into(),
            ));
        }
        let content: serde_json::Value = serde_json::from_str(&script.answer)
            .map_err(|_| RoleError::Unreadable("answer-json: invalid content".into()))?;
        let answer = content
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|b| {
                if b["type"] == "text" {
                    b["text"].as_str()
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let result = if script.failed {
            Err(RoleError::Failed("scripted: scripted turn failed".into()))
        } else if answer.is_empty() {
            Err(RoleError::Unreadable("answer-text: no final text".into()))
        } else {
            Ok(RoleAnswer {
                session: id.clone(),
                turn: 1,
                answer,
            })
        };
        let stored = match &result {
            Ok(value) => RoleKeptWire::Ok(RoleAnswerWire {
                session: value.session.clone(),
                turn: value.turn,
                answer: value.answer.clone(),
            }),
            Err(error) => RoleKeptWire::Err(RoleFailureWire::from_error(error)),
        };
        let value = serde_json::to_string(&stored).unwrap();
        let entries = update_maybe(|d| {
            if kept(d, &who, &key)
                .is_some_and(|k| k.call == "role-turn" && k.session.as_deref() == Some(&id))
            {
                return Ok((Vec::new(), false));
            }
            let s = match get_mut(d, &id) {
                Ok(s) => s,
                Err(_) => {
                    return Err(deleted_role_failure(d, &who, &key, &id).unwrap_or_else(|| {
                        RoleError::Failed("session: pending turn missing".into())
                    }));
                }
            };
            let before = s.entries.len();
            run(s, &script);
            let entries = s.entries[before..].to_vec();
            d.keys.push(Kept {
                owner: who.clone(),
                key: key.clone(),
                call: "role-turn".into(),
                session: Some(id.clone()),
                value: value.clone(),
            });
            if is_held {
                d.pending.retain(|p| p.id != id);
            }
            Ok((entries, true))
        })
        .map_err(|error| match error {
            UpdateError::Change(error) => error,
            UpdateError::Conflict => RoleError::Unavailable("state: retry limit".into()),
            UpdateError::Refused => RoleError::Unavailable("state: commit refused".into()),
        })?;
        #[cfg(all(target_arch = "wasm32", not(test)))]
        if is_held {
            let _ = timers::cancel(&id);
        }
        emit_live(&id, &entries);
        guard.active = false;
        if entries.is_empty() {
            return role_replay(&load(), &who, &key).unwrap_or_else(|| {
                Err(RoleError::Failed(
                    "stored-result: missing key record".into(),
                ))
            });
        }
        result
    }
    async fn profiles() -> Vec<ProfileInfo> {
        let d = load();
        let who = owner();
        let mut names: Vec<_> = d
            .scripts
            .iter()
            .filter(|s| permitted(&d, &who, &s.profile))
            .map(|s| s.profile.clone())
            .collect();
        names.sort();
        names.dedup();
        names
            .into_iter()
            .map(|name| ProfileInfo {
                name,
                backend: "mock".into(),
                model: None,
            })
            .collect()
    }
    async fn check(profile: String, _overlay: String) -> Vec<Refusal> {
        let d = load();
        if d.scripts.iter().any(|s| s.profile == profile) && permitted(&d, &owner(), &profile) {
            vec![]
        } else {
            vec![Refusal {
                field: "profile".into(),
                backend: "mock".into(),
                model: String::new(),
                reason: "no installed role".into(),
            }]
        }
    }
    async fn start(
        key: String,
        profile: String,
        overlay: String,
        input: String,
    ) -> Result<String, Error> {
        let who = owner();
        if key.len() > 256 {
            return Err(Error::TooLarge(256));
        }
        update(|d| {
            if let Some(k) = kept(d, &who, &key) {
                return if k.call == "start" {
                    Ok(k.value.clone())
                } else {
                    Err(key_used())
                };
            }
            if input.len() > 262144 {
                return Err(Error::TooLarge(262144));
            }
            if serde_json::from_str::<serde_json::Value>(&overlay).is_err() {
                return Err(refusal("overlay", "invalid JSON"));
            }
            if !permitted(d, &who, &profile) {
                return Err(refusal("profile", "caller is not pinned to this role"));
            }
            let script = answer(d, &profile, &input)?;
            if d.sessions.iter().filter(|s| s.owner == who).count() >= 64 {
                return Err(Error::Quota);
            }
            if script.outage {
                return Err(Error::Backend("backend: scripted outage".into()));
            }
            d.next += 1;
            let id = format!("mock-{}", d.next);
            let mut s = Session {
                id: id.clone(),
                owner: who.clone(),
                profile: profile.clone(),
                title: String::new(),
                entries: vec![],
                turn: String::new(),
                updated: 0,
            };
            user_turn(&mut s, &input);
            run(&mut s, &script);
            d.sessions.push(s);
            d.keys.push(Kept {
                owner: who.clone(),
                key: key.clone(),
                call: "start".into(),
                session: None,
                value: id.clone(),
            });
            Ok(id)
        })
        .map_err(session_update_error)
    }
    async fn start_in_folder(
        _key: String,
        _profile: String,
        _overlay: String,
        _input: String,
        _folder: String,
    ) -> Result<String, Error> {
        Err(refusal("folder", "mock has no workspace"))
    }
    async fn attach(
        session: String,
        after: u64,
        caps: String,
    ) -> wit_bindgen::rt::async_support::StreamReader<Vec<u8>> {
        attach_owner(session, after, caps).await.body
    }
    async fn drive(session: String) -> Result<(), Error> {
        let d = load();
        get(&d, &session)?;
        Ok(())
    }
    async fn read(
        session: String,
        after: u64,
        before: Option<u64>,
        max: u32,
    ) -> Result<Page, Error> {
        let d = load();
        page(get(&d, &session)?, after, before, max)
    }
    async fn say(session: String, key: String, input: String) -> Result<u64, Error> {
        let who = owner();
        if key.len() > 256 {
            return Err(Error::TooLarge(256));
        }
        let (n, entries) = update(|d| {
            if let Some(k) = kept(d, &who, &key) {
                if k.call != "say" {
                    return Err(key_used());
                }
                if let Some(record) = d.sessions.iter().find(|s| s.id == session) {
                    if record.owner != who {
                        return Err(Error::NotOwner);
                    }
                }
                if k.session.as_deref() != Some(&session) {
                    return Err(refusal("key", "this key was used for another session"));
                }
                return k
                    .value
                    .parse()
                    .map(|n| (n, Vec::new()))
                    .map_err(|_| key_used());
            }
            if input.len() > 262144 {
                return Err(Error::TooLarge(262144));
            }
            let profile = get_for(d, &session, &who)?.profile.clone();
            let script = answer(d, &profile, &input)?;
            if script.outage {
                return Err(Error::Backend("backend: scripted outage".into()));
            }
            let s = get_mut(d, &session)?;
            let before = s.entries.len();
            user_turn(s, &input);
            let n = before as u64 + 1;
            run(s, &script);
            let entries = s.entries[before..].to_vec();
            d.keys.push(Kept {
                owner: who.clone(),
                key: key.clone(),
                call: "say".into(),
                session: Some(session.clone()),
                value: n.to_string(),
            });
            Ok((n, entries))
        })
        .map_err(session_update_error)?;
        emit_live(&session, &entries);
        Ok(n)
    }
    async fn answer(
        _session: String,
        _key: String,
        _ask: String,
        _decision: String,
    ) -> Result<(), Error> {
        Err(refusal("ask", "mock has no asks"))
    }
    async fn interrupt(session: String, _replacement: Option<String>) -> Result<(), Error> {
        let d = load();
        get(&d, &session)?;
        Ok(())
    }
    async fn cancel(session: String) {
        let d = load();
        let _ = get(&d, &session);
    }
    async fn list(after: Option<String>, max: u32) -> Result<Vec<SessionInfo>, Error> {
        if max == 0 {
            return Err(refusal("max", "max must be at least 1"));
        }
        let d = load();
        let who = owner();
        let owned: Vec<_> = d.sessions.iter().filter(|s| s.owner == who).collect();
        let start = match after {
            Some(id) => match owned.iter().position(|s| s.id == id) {
                Some(i) => i + 1,
                None => return Ok(vec![]),
            },
            None => 0,
        };
        Ok(owned
            .into_iter()
            .skip(start)
            .take(max.min(256) as usize)
            .map(info)
            .collect())
    }
    async fn rename(session: String, title: String) -> Result<(), Error> {
        update(|d| {
            get_mut(d, &session)?.title = title.clone();
            Ok(())
        })
        .map_err(session_update_error)
    }
    async fn delete(session: String) -> Result<(), Error> {
        let pending = update(|d| {
            get(d, &session)?;
            let mut pending = false;
            if let Some(pos) = d.pending.iter().position(|p| p.id == session) {
                let role = d.pending.remove(pos);
                pending = true;
                if kept(d, &role.owner, &role.key).is_none() {
                    d.keys.push(Kept {
                        owner: role.owner,
                        key: role.key,
                        call: "role-turn".into(),
                        session: Some(session.clone()),
                        value: serde_json::to_string(&RoleKeptWire::Err(RoleFailureWire::Failed(
                            "deleted: owner deleted the running role session".into(),
                        )))
                        .unwrap(),
                    });
                }
            }
            d.sessions.retain(|s| s.id != session);
            Ok(pending)
        })
        .map_err(session_update_error)?;
        #[cfg(all(target_arch = "wasm32", not(test)))]
        if pending {
            let _ = timers::cancel(&session);
        }
        #[cfg(any(test, not(target_arch = "wasm32")))]
        let _ = pending;
        close_live(&session);
        Ok(())
    }
    async fn queued(session: String) -> Result<Vec<QueuedInput>, Error> {
        let d = load();
        get(&d, &session)?;
        Ok(vec![])
    }
    async fn unqueue(session: String, _n: u64) -> Result<(), Error> {
        let d = load();
        get(&d, &session)?;
        Err(Error::UnknownInput)
    }
    async fn take_back(session: String, _allow: String) -> Result<(), Error> {
        let d = load();
        get(&d, &session)?;
        Err(Error::UnknownAllow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_role_timer_records_one_interruption_and_one_key() {
        let mut d = Data::default();
        let mut s = session();
        user_turn(&mut s, "held");
        d.sessions.push(s);
        d.pending.push(PendingRole {
            id: "mock-1".into(),
            owner: "local/rating".into(),
            key: "k".into(),
            beat_ms: 100,
        });
        assert!(!settle_stale_role(&mut d, "mock-1", 2_099));
        assert_eq!(d.sessions[0].entries.len(), 2);
        assert!(settle_stale_role(&mut d, "mock-1", 2_100));
        assert!(!settle_stale_role(&mut d, "mock-1", 4_100));
        assert_eq!(d.sessions[0].entries.len(), 3);
        assert_eq!(d.keys.len(), 1);
        assert!(d.sessions[0].turn.contains("interrupted"));
    }
    fn session() -> Session {
        Session {
            id: "mock-1".into(),
            owner: "local/rating".into(),
            profile: "rater".into(),
            title: String::new(),
            entries: vec![],
            turn: String::new(),
            updated: 0,
        }
    }
    #[test]
    fn ac1_script_writes_message_then_idle_and_failed_turn() {
        let mut s = session();
        run(
            &mut s,
            &Script {
                profile: "rater".into(),
                subject: "[]".into(),
                answer: r#"[{"type":"text","text":"yes"}]"#.into(),
                failed: false,
                outage: false,
            },
        );
        let p = page(&s, 0, None, 10).unwrap();
        assert_eq!(p.entries.len(), 2);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&p.entries[0]).unwrap()["kind"],
            "message"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&p.entries[1]).unwrap()["body"]["state"],
            "idle"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&s.turn).unwrap()["stop"]["kind"],
            "completed"
        );
        let mut failed = session();
        run(
            &mut failed,
            &Script {
                profile: "rater".into(),
                subject: "[]".into(),
                answer: "[]".into(),
                failed: true,
                outage: false,
            },
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&failed.turn).unwrap()["stop"]["kind"],
            "failed"
        );
    }
    #[test]
    fn ac3_read_paginates_and_missing_subject_refuses() {
        let mut s = session();
        run(
            &mut s,
            &Script {
                profile: "rater".into(),
                subject: "[]".into(),
                answer: "[]".into(),
                failed: false,
                outage: false,
            },
        );
        assert_eq!(page(&s, 0, None, 1).unwrap().last, 2);
        assert_eq!(page(&s, 1, None, 1).unwrap().last, 2);
        assert!(page(&s, 0, None, 0).is_err());
        assert!(answer(&Data::default(), "rater", "[]").is_err());
    }
    #[test]
    fn ac2_owner_scope_and_start_keys() {
        let mut d = Data::default();
        let s = session();
        d.sessions.push(s);
        assert!(get_for(&d, "mock-1", "local/rating").is_ok());
        assert!(matches!(
            get_for(&d, "mock-1", "local/ranking"),
            Err(Error::NotOwner)
        ));
        assert!(matches!(
            get_for(&d, "missing", "local/rating"),
            Err(Error::UnknownSession)
        ));
    }
}

#[cfg(test)]
mod fake {
    use std::{cell::RefCell, collections::HashMap};
    thread_local! {
        static WHO: RefCell<String> = RefCell::new("page".into());
        static KV: RefCell<HashMap<String, Vec<u8>>> = RefCell::new(HashMap::new());
        static BEFORE_PUT: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
        static CONFLICTS: RefCell<usize> = const { RefCell::new(0) };
        static FAIL_COMMIT: RefCell<bool> = const { RefCell::new(false) };
        static CANCELLED: RefCell<bool> = const { RefCell::new(false) };
        static PUT_ATTEMPTS: RefCell<usize> = const { RefCell::new(0) };
        static COMMIT_ATTEMPTS: RefCell<usize> = const { RefCell::new(0) };
    }
    pub fn reset() {
        WHO.with(|x| *x.borrow_mut() = "page".into());
        KV.with(|x| x.borrow_mut().clear());
        BEFORE_PUT.with(|x| *x.borrow_mut() = None);
        CONFLICTS.with(|x| *x.borrow_mut() = 0);
        FAIL_COMMIT.with(|x| *x.borrow_mut() = false);
        CANCELLED.with(|x| *x.borrow_mut() = false);
        PUT_ATTEMPTS.with(|x| *x.borrow_mut() = 0);
        COMMIT_ATTEMPTS.with(|x| *x.borrow_mut() = 0);
    }
    pub fn who(value: &str) {
        WHO.with(|x| *x.borrow_mut() = value.into());
    }
    pub fn fail_commit() {
        FAIL_COMMIT.with(|x| *x.borrow_mut() = true);
    }
    pub fn conflicts(count: usize) {
        CONFLICTS.with(|x| *x.borrow_mut() = count);
    }
    pub fn cancel() {
        CANCELLED.with(|x| *x.borrow_mut() = true);
    }
    pub fn put_attempts() -> usize {
        PUT_ATTEMPTS.with(|x| *x.borrow())
    }
    pub fn commit_attempts() -> usize {
        COMMIT_ATTEMPTS.with(|x| *x.borrow())
    }
    pub mod caller {
        pub fn identity() -> Result<String, ()> {
            Ok(super::WHO.with(|x| x.borrow().clone()))
        }
        pub fn cancelled() -> bool {
            super::CANCELLED.with(|x| *x.borrow())
        }
        pub async fn on_cancel() {
            std::future::pending::<()>().await
        }
    }
    pub mod state {
        #[derive(Debug)]
        pub enum StateError {
            Conflict,
            Refused,
        }
        pub fn get(key: &str) -> Result<Option<Vec<u8>>, ()> {
            Ok(super::KV.with(|x| x.borrow().get(key).cloned()))
        }
        pub fn put(key: &str, value: &[u8]) -> Result<(), StateError> {
            super::PUT_ATTEMPTS.with(|x| *x.borrow_mut() += 1);
            if super::CANCELLED.with(|x| *x.borrow()) {
                return Err(StateError::Refused);
            }
            super::KV.with(|x| {
                super::BEFORE_PUT.with(|before| {
                    if before.borrow().is_none() {
                        *before.borrow_mut() = x.borrow().get(key).cloned();
                    }
                });
                x.borrow_mut().insert(key.into(), value.to_vec());
            });
            Ok(())
        }
        pub fn commit() -> Result<(), StateError> {
            super::COMMIT_ATTEMPTS.with(|x| *x.borrow_mut() += 1);
            let conflict = super::CONFLICTS.with(|x| {
                let mut count = x.borrow_mut();
                if *count == 0 {
                    false
                } else {
                    *count -= 1;
                    true
                }
            });
            if conflict {
                super::BEFORE_PUT.with(|before| {
                    let old = before.borrow_mut().take();
                    super::KV.with(|kv| {
                        if let Some(old) = old {
                            kv.borrow_mut().insert("mock".into(), old);
                        } else {
                            kv.borrow_mut().remove("mock");
                        }
                    });
                });
                return Err(StateError::Conflict);
            }
            super::BEFORE_PUT.with(|x| *x.borrow_mut() = None);
            if super::FAIL_COMMIT.with(|x| *x.borrow()) {
                Err(StateError::Refused)
            } else {
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    #[test]
    fn s638_f1_1_cancelled_held_role_refuses_put_without_a_trap() {
        use std::{
            future::Future,
            task::{Context, Poll, Waker},
        };
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), "held".into(), "[]".into(), false).unwrap();
        <Mock as ScriptGuest>::hold("rater".into(), "held".into()).unwrap();
        fake::who("local/c5client");
        let mut turn = Box::pin(<Mock as Guest>::role_turn(
            "dropped".into(),
            "rater".into(),
            "held".into(),
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(turn.as_mut().poll(&mut cx).is_pending());
        assert!(turn.as_mut().poll(&mut cx).is_pending());
        let before = fake::put_attempts();
        fake::cancel();
        assert!(matches!(turn.as_mut().poll(&mut cx),
            Poll::Ready(Err(RoleError::Failed(cause))) if cause == "cancelled: caller dropped role turn"));
        assert_eq!(
            fake::put_attempts(),
            before,
            "cancelled caller writes nothing"
        );
    }
    #[test]
    fn s638_f1_1_refused_put_is_returned_without_a_panic() {
        fake::reset();
        fake::cancel();
        assert!(matches!(
            update(|d| {
                d.next += 1;
                Ok::<_, ()>(())
            }),
            Err(UpdateError::Refused)
        ));
        assert_eq!(fake::put_attempts(), 1);
        assert_eq!(fake::commit_attempts(), 0);
    }
    #[test]
    fn s638_p1_1_outage_and_hold_refuse_uninstalled_before_size() {
        fake::reset();
        let big = "x".repeat(65_537);
        assert_eq!(
            <Mock as ScriptGuest>::outage("none".into(), big.clone()),
            Err("no installed role".into())
        );
        assert_eq!(
            <Mock as ScriptGuest>::hold("none".into(), big),
            Err("no installed role".into())
        );
    }
    #[test]
    fn s638_p1_2_commit_refusal_stops_after_one_attempt_and_seven_conflicts_pass() {
        fake::reset();
        fake::fail_commit();
        assert!(matches!(
            update(|d| {
                d.next += 1;
                Ok::<_, ()>(())
            }),
            Err(UpdateError::Refused)
        ));
        assert_eq!(fake::commit_attempts(), 1);

        fake::reset();
        fake::conflicts(7);
        assert_eq!(
            update(|d| {
                d.next += 1;
                Ok::<_, ()>(d.next)
            })
            .unwrap(),
            1
        );
        assert_eq!(fake::commit_attempts(), 8);
        assert_eq!(load().next, 1);
    }
    #[test]
    fn s638_p1_3_existing_allow_and_unchanged_mutation_do_not_write() {
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), "item".into(), "[]".into(), false).unwrap();
        <Mock as ScriptGuest>::allow("local/client".into(), "rater".into()).unwrap();
        let before = fake::put_attempts();
        <Mock as ScriptGuest>::allow("local/client".into(), "rater".into()).unwrap();
        assert_eq!(fake::put_attempts(), before);
        assert_eq!(update_maybe(|_d| Ok::<_, ()>((42, false))).unwrap(), 42);
        assert_eq!(fake::put_attempts(), before);
    }
    #[test]
    fn s638_p1_2_stale_timer_keeps_one_role_key_after_release() {
        use std::{
            future::Future,
            task::{Context, Poll, Waker},
        };
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), "held".into(), "[]".into(), false).unwrap();
        <Mock as ScriptGuest>::hold("rater".into(), "held".into()).unwrap();
        fake::who("local/c5client");
        let mut turn = Box::pin(<Mock as Guest>::role_turn(
            "stale".into(),
            "rater".into(),
            "held".into(),
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(turn.as_mut().poll(&mut cx).is_pending());
        assert!(turn.as_mut().poll(&mut cx).is_pending());
        let mut d = load();
        let id = d.sessions[0].id.clone();
        assert!(settle_stale_role(&mut d, &id, 3_000));
        save(&d).unwrap();
        fake::who("page");
        <Mock as ScriptGuest>::release("rater".into(), "held".into()).unwrap();
        fake::who("local/c5client");
        assert!(matches!(turn.as_mut().poll(&mut cx),
            Poll::Ready(Err(RoleError::Failed(cause))) if cause == "cancelled: caller dropped role turn"));
        assert_eq!(load().keys.len(), 1);
        assert_eq!(load().sessions[0].entries.len(), 3);
    }
    #[test]
    fn s638_p1_6_corrupt_kept_record_replays_its_failure() {
        use std::{
            future::Future,
            task::{Context, Poll, Waker},
        };
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "held".into(),
            r#"[{"type":"text","text":"answer"}]"#.into(),
            false,
        )
        .unwrap();
        <Mock as ScriptGuest>::hold("rater".into(), "held".into()).unwrap();
        fake::who("local/c5client");
        let mut turn = Box::pin(<Mock as Guest>::role_turn(
            "corrupt".into(),
            "rater".into(),
            "held".into(),
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(turn.as_mut().poll(&mut cx).is_pending());
        assert!(turn.as_mut().poll(&mut cx).is_pending());
        let mut d = load();
        d.keys.push(Kept {
            owner: "local/c5client".into(),
            key: "corrupt".into(),
            call: "role-turn".into(),
            session: Some(d.sessions[0].id.clone()),
            value: "bad json".into(),
        });
        save(&d).unwrap();
        fake::who("page");
        <Mock as ScriptGuest>::release("rater".into(), "held".into()).unwrap();
        fake::who("local/c5client");
        assert!(
            matches!(turn.as_mut().poll(&mut cx), Poll::Ready(Err(RoleError::Failed(cause))) if cause == "stored-result: unreadable key record")
        );
        assert_eq!(load().keys.len(), 1);
    }
    #[test]
    fn s638_ac1_conflict_reloads_and_reapplies_once() {
        fake::reset();
        fake::conflicts(2);
        let next = update(|d| {
            d.next += 1;
            Ok::<_, ()>(d.next)
        })
        .unwrap();
        assert_eq!(next, 1);
        assert_eq!(load().next, 1);
    }
    #[test]
    fn s638_ac3_conflict_retry_is_bounded() {
        fake::reset();
        fake::conflicts(8);
        assert!(matches!(
            update(|d| {
                d.next += 1;
                Ok::<_, ()>(d.next)
            }),
            Err(UpdateError::Conflict)
        ));
        assert_eq!(load().next, 0);
    }
    #[test]
    fn s591_p3_1_role_turn_bounds_the_serialized_acp_text_block() {
        fake::reset();
        let quotes = "\"".repeat(131_072);
        assert!(matches!(
            ready(<Mock as Guest>::role_turn("quotes".into(), "rater".into(), quotes)),
            Err(RoleError::Refused(cause)) if cause == "serialized ACP text block exceeds 256 KiB"
        ));
    }
    fn ready<F: std::future::Future>(future: F) -> F::Output {
        use std::{
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
                return value;
            }
        }
    }
    const IN1: &str = r#"[{"type":"text","text":"item-1"}]"#;
    const IN2: &str = r#"[{"type":"text","text":"item-2"}]"#;
    fn setup() {
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), IN1.into(), "[]".into(), false).unwrap();
        <Mock as ScriptGuest>::install("rater".into(), IN2.into(), "[]".into(), false).unwrap();
        fake::who("local/rating");
    }
    #[test]
    fn ac1_direct_attach_replays_in_order_and_rejects_other_owner_in_band() {
        setup();
        let id = ready(<Mock as Guest>::start(
            "a".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        let items = attachment_items(&id, 0);
        let json: Vec<serde_json::Value> = items
            .iter()
            .map(|b| serde_json::from_slice(b).unwrap())
            .collect();
        assert_eq!(json.len(), 5);
        for (i, item) in json.iter().enumerate().take(4) {
            assert_eq!(item["_meta"]["watane"]["entry"]["i"], i + 1);
        }
        assert_eq!(json[4]["_meta"]["watane"]["type"], "synced");
        fake::who("local/other");
        let error: serde_json::Value =
            serde_json::from_slice(&attachment_items(&id, 0)[0]).unwrap();
        assert_eq!(error["_meta"]["watane"]["type"], "error");
    }
    #[test]
    fn s424_r2_attach_items_follow_technical_9_4_wire() {
        setup();
        let id = ready(<Mock as Guest>::start(
            "wire".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        let items = attachment_items(&id, 0);
        for item in &items {
            let item: serde_json::Value = serde_json::from_slice(item).unwrap();
            assert!(item.get("type").is_none(), "bare attach item: {item}");
            assert!(item["_meta"]["watane"]["type"].is_string(), "{item}");
        }
        assert_eq!(items.len(), 5);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&items[4]).unwrap()["_meta"]["watane"]
                ["through"],
            4
        );

        let mut d = load();
        let s = get_mut(&mut d, &id).unwrap();
        while s.entries.len() < 129 {
            entry(s, "part", serde_json::json!({"text":"small"}));
        }
        save(&d).unwrap();
        let behind = attachment_items(&id, 0);
        assert_eq!(behind.len(), 1);
        let item: serde_json::Value = serde_json::from_slice(&behind[0]).unwrap();
        assert_eq!(item["_meta"]["watane"]["type"], "error");
        assert_eq!(item["_meta"]["watane"]["code"], "behind");
        assert_eq!(
            item["_meta"]["watane"]["message"],
            "Read pages before attaching"
        );
        assert_eq!(item["_meta"]["watane"]["through"], 129);

        let mut d = load();
        let s = get_mut(&mut d, &id).unwrap();
        s.entries.truncate(4);
        entry(s, "part", serde_json::json!({"text":"x".repeat(1_100_000)}));
        entry(s, "part", serde_json::json!({"text":"y".repeat(1_100_000)}));
        save(&d).unwrap();
        let behind = attachment_items(&id, 0);
        assert_eq!(behind.len(), 1);
        let item: serde_json::Value = serde_json::from_slice(&behind[0]).unwrap();
        assert_eq!(item["_meta"]["watane"]["code"], "behind");
        assert_eq!(item["_meta"]["watane"]["through"], 6);
    }
    #[test]
    fn ac2_role_turn_returns_text_session_turn_and_reuses_key() {
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "prompt".into(),
            r#"[{"type":"text","text":"rated"}]"#.into(),
            false,
        )
        .unwrap();
        fake::who("local/rating");
        let a = ready(<Mock as Guest>::role_turn(
            "k".into(),
            "rater".into(),
            "prompt".into(),
        ))
        .unwrap();
        let b = ready(<Mock as Guest>::role_turn(
            "k".into(),
            "rater".into(),
            "prompt".into(),
        ))
        .unwrap();
        assert_eq!(
            (a.session.as_str(), a.turn, a.answer.as_str()),
            ("mock-1", 1, "rated")
        );
        assert_eq!(a.session, b.session);
        assert_eq!(ready(<Mock as Guest>::list(None, 10)).unwrap().len(), 1);
    }
    #[test]
    fn ac4_role_turn_owner_cap_code_and_delete_reopens_slot() {
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "prompt".into(),
            r#"[{"type":"text","text":"rated"}]"#.into(),
            false,
        )
        .unwrap();
        <Mock as ScriptGuest>::outage("rater".into(), "outage".into()).unwrap();
        <Mock as ScriptGuest>::allow("local/rating".into(), "rater".into()).unwrap();
        <Mock as ScriptGuest>::allow("local/other".into(), "rater".into()).unwrap();
        fake::who("local/rating");
        let mut ids = Vec::new();
        for n in 0..64 {
            ids.push(
                ready(<Mock as Guest>::start(
                    format!("fill-{n}"),
                    "rater".into(),
                    "{}".into(),
                    "prompt".into(),
                ))
                .unwrap(),
            );
        }
        let capped = ready(<Mock as Guest>::role_turn(
            "cap".into(),
            "rater".into(),
            "prompt".into(),
        ));
        assert!(
            matches!(capped, Err(RoleError::Unavailable(cause)) if cause.starts_with("session-limit: 64 stored sessions per owner") && cause.contains("delete"))
        );
        assert!(matches!(
            ready(<Mock as Guest>::start(
                "full-start".into(),
                "rater".into(),
                "{}".into(),
                "prompt".into()
            )),
            Err(Error::Quota)
        ));
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "full-outage".into(), "rater".into(), "outage".into()
            )),
            Err(RoleError::Unavailable(cause)) if cause.starts_with("session-limit: ")
        ));
        assert!(matches!(
            ready(<Mock as Guest>::start(
                "full-outage-start".into(),
                "rater".into(),
                "{}".into(),
                "outage".into()
            )),
            Err(Error::Quota)
        ));
        fake::who("local/other");
        assert!(ready(<Mock as Guest>::role_turn(
            "other-owner".into(),
            "rater".into(),
            "prompt".into()
        ))
        .is_ok());
        fake::who("local/rating");
        ready(<Mock as Guest>::delete(ids.pop().unwrap())).unwrap();
        assert!(ready(<Mock as Guest>::role_turn(
            "after-delete".into(),
            "rater".into(),
            "prompt".into()
        ))
        .is_ok());
    }
    #[test]
    fn ac1_agt_f_58_deleted_role_sessions_reuse_owner_slot_and_key() {
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "prompt".into(),
            r#"[{"type":"text","text":"rated"}]"#.into(),
            false,
        )
        .unwrap();
        <Mock as ScriptGuest>::allow("local/rating".into(), "rater".into()).unwrap();
        fake::who("local/rating");
        for n in 0..65 {
            let key = format!("role-{n}");
            let answer = ready(<Mock as Guest>::role_turn(
                key.clone(),
                "rater".into(),
                "prompt".into(),
            ))
            .unwrap();
            assert_eq!(answer.answer, "rated");
            fake::who("local/other");
            assert!(matches!(
                ready(<Mock as Guest>::delete(answer.session.clone())),
                Err(Error::NotOwner)
            )); // AGT-F-7
            fake::who("local/rating");
            ready(<Mock as Guest>::delete(answer.session.clone())).unwrap();
            assert_eq!(
                ready(<Mock as Guest>::role_turn(
                    key,
                    "rater".into(),
                    "prompt".into()
                ))
                .unwrap()
                .session,
                answer.session
            );
        }
    }
    #[test]
    fn ac2_kept_role_sessions_fill_owner_cap() {
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "prompt".into(),
            r#"[{"type":"text","text":"rated"}]"#.into(),
            false,
        )
        .unwrap();
        <Mock as ScriptGuest>::allow("local/rating".into(), "rater".into()).unwrap();
        fake::who("local/rating");
        for n in 0..64 {
            ready(<Mock as Guest>::role_turn(
                format!("k{n}"),
                "rater".into(),
                "prompt".into(),
            ))
            .unwrap();
        }
        let capped = ready(<Mock as Guest>::role_turn(
            "over".into(),
            "rater".into(),
            "prompt".into(),
        ));
        assert!(
            matches!(capped, Err(RoleError::Unavailable(ref c)) if c == "session-limit: 64 stored sessions per owner; delete a session to free a slot"),
            "{capped:?}"
        );
        let kept = ready(<Mock as Guest>::list(None, 100)).unwrap();
        assert_eq!(kept.len(), 64);
        fake::who("local/other");
        assert!(matches!(
            ready(<Mock as Guest>::delete(kept[0].id.clone())),
            Err(Error::NotOwner)
        ));
    }
    #[test]
    fn ac3_script_failure_is_named_and_role_errors_are_typed() {
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), "fail".into(), "[]".into(), true).unwrap();
        <Mock as ScriptGuest>::install("rater".into(), "empty".into(), "[]".into(), false).unwrap();
        fake::who("local/rating");
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "a".into(),
                "rater".into(),
                "fail".into()
            )),
            Err(RoleError::Failed(_))
        ));
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "b".into(),
                "rater".into(),
                "empty".into()
            )),
            Err(RoleError::Unreadable(_))
        ));
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "c".into(),
                "rater".into(),
                "missing".into()
            )),
            Err(RoleError::Refused(_))
        ));
        fake::who("host");
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "d".into(),
                "rater".into(),
                "fail".into()
            )),
            Err(RoleError::NotAllowed(_))
        ));
        fake::who("local/rating");
        fake::fail_commit();
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "e".into(),
                "rater".into(),
                "fail".into()
            )),
            Err(RoleError::Unavailable(cause)) if !cause.starts_with("session-limit:")
        ));
    }
    #[test]
    fn ac2_pinned_role_denies_unpinned_client() {
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "item-1".into(),
            r#"[{"type":"text","text":"rated"}]"#.into(),
            false,
        )
        .unwrap();
        <Mock as ScriptGuest>::allow("local/c5client".into(), "rater".into()).unwrap();
        fake::who("local/c5observer");
        assert!(ready(<Mock as Guest>::profiles()).is_empty());
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "denied".into(),
                "rater".into(),
                "item-1".into()
            )),
            Err(RoleError::NotAllowed(_))
        ));
        assert!(ready(<Mock as Guest>::list(None, 10)).unwrap().is_empty());
        fake::who("local/c5client");
        assert!(ready(<Mock as Guest>::role_turn(
            "allowed".into(),
            "rater".into(),
            "item-1".into()
        ))
        .is_ok());
    }
    #[test]
    fn ac2_scripted_outage_returns_unavailable_without_turn() {
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "item-1".into(),
            r#"[{"type":"text","text":"rated"}]"#.into(),
            false,
        )
        .unwrap();
        <Mock as ScriptGuest>::outage("rater".into(), "item-outage".into()).unwrap();
        fake::who("local/c5client");
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "outage".into(),
                "rater".into(),
                "item-outage".into()
            )),
            Err(RoleError::Unavailable(cause)) if !cause.starts_with("session-limit:")
        ));
        assert!(ready(<Mock as Guest>::list(None, 10)).unwrap().is_empty());
    }
    #[test]
    fn ac2_held_role_releases_or_cancels() {
        use std::{
            future::Future,
            task::{Context, Poll, Waker},
        };
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "item-cancel".into(),
            r#"[{"type":"text","text":"rated"}]"#.into(),
            false,
        )
        .unwrap();
        <Mock as ScriptGuest>::hold("rater".into(), "item-cancel".into()).unwrap();
        fake::who("local/c5client");
        let mut future = Box::pin(<Mock as Guest>::role_turn(
            "held".into(),
            "rater".into(),
            "item-cancel".into(),
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&load().sessions[0].turn).unwrap()["state"],
            "running"
        );
        fake::who("page");
        <Mock as ScriptGuest>::release("rater".into(), "item-cancel".into()).unwrap();
        fake::who("local/c5client");
        assert!(matches!(future.as_mut().poll(&mut cx), Poll::Ready(Ok(_))));
        assert!(
            load().pending.is_empty(),
            "completed held turn has no pending entry"
        );
    }
    #[test]
    fn ac2_drop_while_held_records_interrupted_turn() {
        use std::{
            future::Future,
            task::{Context, Waker},
        };
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), "item-cancel".into(), "[]".into(), false)
            .unwrap();
        <Mock as ScriptGuest>::hold("rater".into(), "item-cancel".into()).unwrap();
        fake::who("local/c5client");
        let mut future = Box::pin(<Mock as Guest>::role_turn(
            "held-drop".into(),
            "rater".into(),
            "item-cancel".into(),
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        drop(future);
        let d = load();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&d.sessions[0].turn).unwrap()["stop"]["kind"],
            "interrupted"
        );
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "held-drop".into(),
                "rater".into(),
                "item-cancel".into()
            )),
            Err(RoleError::Failed(_))
        ));
    }
    #[test]
    fn s546_ac1_deleted_held_role_replays_failure_without_starting_again() {
        use std::{
            future::Future,
            task::{Context, Waker},
        };
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), "held".into(), "[]".into(), false).unwrap();
        <Mock as ScriptGuest>::hold("rater".into(), "held".into()).unwrap();
        fake::who("local/c5client");
        let mut future = Box::pin(<Mock as Guest>::role_turn(
            "same".into(),
            "rater".into(),
            "held".into(),
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        assert!(future.as_mut().poll(&mut cx).is_pending());
        let id = load().sessions[0].id.clone();
        assert!(load()
            .pending
            .iter()
            .any(|p| p.id == id && p.owner == "local/c5client" && p.key == "same"));
        ready(<Mock as Guest>::delete(id.clone())).unwrap();
        assert_eq!(
            load().keys.len(),
            1,
            "delete must settle the pending role key"
        );
        assert!(
            matches!(ready(<Mock as Guest>::role_turn("same".into(), "rater".into(), "held".into())), Err(RoleError::Failed(cause)) if cause.starts_with("deleted:"))
        );
        assert!(load().sessions.is_empty());
        fake::who("page");
        <Mock as ScriptGuest>::release("rater".into(), "held".into()).unwrap();
        fake::who("local/c5client");
        assert!(
            matches!(future.as_mut().poll(&mut cx), Poll::Ready(Err(RoleError::Failed(cause))) if cause == "deleted: owner deleted the running role session")
        );
        let mut d = load();
        assert!(!settle_stale_role(&mut d, &id, 3_000));
        assert_eq!(d.keys.len(), 1);
        drop(future);
        assert_eq!(load().keys.len(), 1);
    }
    #[test]
    fn s549_p1_2_foreign_kept_record_does_not_replace_missing_session_failure() {
        use std::{
            future::Future,
            task::{Context, Poll, Waker},
        };
        for (call, session) in [("role-turn", "other-session"), ("start", "same-session")] {
            fake::reset();
            <Mock as ScriptGuest>::install("rater".into(), "held".into(), "[]".into(), false)
                .unwrap();
            <Mock as ScriptGuest>::hold("rater".into(), "held".into()).unwrap();
            fake::who("local/c5client");
            let mut future = Box::pin(<Mock as Guest>::role_turn(
                "same".into(),
                "rater".into(),
                "held".into(),
            ));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(future.as_mut().poll(&mut cx).is_pending());
            assert!(future.as_mut().poll(&mut cx).is_pending());
            let mut d = load();
            let id = d.sessions[0].id.clone();
            d.sessions.clear();
            d.keys.push(Kept {
                owner: "local/c5client".into(),
                key: "same".into(),
                call: call.into(),
                session: Some(if session == "same-session" {
                    id
                } else {
                    session.into()
                }),
                value: serde_json::to_string(&RoleKeptWire::Err(RoleFailureWire::Failed(
                    "foreign failure".into(),
                )))
                .unwrap(),
            });
            save(&d).unwrap();
            fake::who("page");
            <Mock as ScriptGuest>::release("rater".into(), "held".into()).unwrap();
            fake::who("local/c5client");
            assert!(
                matches!(future.as_mut().poll(&mut cx), Poll::Ready(Err(RoleError::Failed(cause))) if cause == "session: pending turn missing")
            );
        }
    }
    #[test]
    fn ac2_dropped_role_turn_records_interruption_and_replay_failure() {
        use std::{
            future::Future,
            task::{Context, Poll, Waker},
        };
        fake::reset();
        <Mock as ScriptGuest>::install(
            "rater".into(),
            "prompt".into(),
            r#"[{"type":"text","text":"rated"}]"#.into(),
            false,
        )
        .unwrap();
        fake::who("local/rating");
        let mut future = Box::pin(<Mock as Guest>::role_turn(
            "dropped".into(),
            "rater".into(),
            "prompt".into(),
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(future.as_mut().poll(&mut cx), Poll::Pending));
        drop(future);
        let state = load();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&state.sessions[0].turn).unwrap()["stop"]
                ["kind"],
            "interrupted"
        );
        assert!(matches!(
            ready(<Mock as Guest>::role_turn(
                "dropped".into(),
                "rater".into(),
                "prompt".into()
            )),
            Err(RoleError::Failed(_))
        ));
        assert_eq!(state.sessions.len(), 1);
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn regress_s239_mock_page_has_no_inline_script() {
        let html = include_str!("../../ui/index.html");
        let mut rest = html;
        while let Some(i) = rest.find("<script") {
            let end = i + rest[i..].find('>').unwrap();
            assert!(
                rest[i..=end].contains("src="),
                "inline <script> is blocked by Watane's CSP (script-src 'self')"
            );
            rest = &rest[end + 1..];
        }
    }
    #[test]
    fn adv_s239_start_key_after_delete() {
        setup();
        let a = ready(<Mock as Guest>::start(
            "k".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        ready(<Mock as Guest>::delete(a.clone())).unwrap();
        let b = ready(<Mock as Guest>::start(
            "k".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        assert_eq!(a, b);
        assert!(ready(<Mock as Guest>::list(None, 64)).unwrap().is_empty());
    }
    #[test]
    fn adv_s239_say_key_reused_on_other_session() {
        setup();
        let a = ready(<Mock as Guest>::start(
            "ka".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        let b = ready(<Mock as Guest>::start(
            "kb".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        ready(<Mock as Guest>::say(a, "k2".into(), IN2.into())).unwrap();
        assert!(matches!(
            ready(<Mock as Guest>::say(b, "k2".into(), IN2.into())),
            Err(Error::Refused(_))
        ));
    }
    #[test]
    fn adv_s239_say_reuses_start_key() {
        setup();
        let a = ready(<Mock as Guest>::start(
            "k".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        assert!(matches!(
            ready(<Mock as Guest>::say(a, "k".into(), IN2.into())),
            Err(Error::Refused(_))
        ));
    }
    #[test]
    fn held_s239_owner_scope_and_idempotence() {
        setup();
        let a = ready(<Mock as Guest>::start(
            "k".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        assert_eq!(
            ready(<Mock as Guest>::start(
                "k".into(),
                "rater".into(),
                "{}".into(),
                IN1.into()
            ))
            .unwrap(),
            a
        );
        assert_eq!(
            ready(<Mock as Guest>::read(a.clone(), 0, None, 64))
                .unwrap()
                .last,
            4
        );
        ready(<Mock as Guest>::say(a.clone(), "more".into(), IN2.into())).unwrap();
        let n = ready(<Mock as Guest>::read(a.clone(), 0, None, 64))
            .unwrap()
            .last;
        ready(<Mock as Guest>::say(a.clone(), "more".into(), IN2.into())).unwrap();
        assert_eq!(
            ready(<Mock as Guest>::read(a.clone(), 0, None, 64))
                .unwrap()
                .last,
            n
        );
        fake::who("local/ranking");
        assert!(matches!(
            ready(<Mock as Guest>::read(a.clone(), 0, None, 64)),
            Err(Error::NotOwner)
        ));
        let refused = attachment_items(&a, 0);
        let message: serde_json::Value = serde_json::from_slice(&refused[0]).unwrap();
        assert_eq!(message["_meta"]["watane"]["type"], "error");
        assert!(matches!(
            ready(<Mock as Guest>::say(a.clone(), "other".into(), IN2.into())),
            Err(Error::NotOwner)
        ));
        assert!(matches!(
            ready(<Mock as Guest>::rename(a.clone(), "title".into())),
            Err(Error::NotOwner)
        ));
        assert!(matches!(
            ready(<Mock as Guest>::delete(a.clone())),
            Err(Error::NotOwner)
        ));
        assert!(ready(<Mock as Guest>::list(None, 64)).unwrap().is_empty());
        assert!(
            <Mock as ScriptGuest>::install("rater".into(), IN1.into(), "[]".into(), false).is_err()
        );
        assert!(<Mock as ScriptGuest>::clear().is_err());
        fake::who("local/rating");
        assert_eq!(
            ready(<Mock as Guest>::read(a, 0, None, 64)).unwrap().last,
            n
        );
    }
    #[test]
    fn ac_s245_owner_keys_and_replay_scope() {
        setup();
        let a = ready(<Mock as Guest>::start(
            "shared".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        assert!(matches!(
            ready(<Mock as Guest>::say(a.clone(), "shared".into(), IN2.into())),
            Err(Error::Refused(_))
        ));
        ready(<Mock as Guest>::say(
            a.clone(),
            "say-key".into(),
            IN2.into(),
        ))
        .unwrap();
        assert!(matches!(
            ready(<Mock as Guest>::start(
                "say-key".into(),
                "rater".into(),
                "{}".into(),
                IN1.into()
            )),
            Err(Error::Refused(_))
        ));
        fake::who("local/ranking");
        let b = ready(<Mock as Guest>::start(
            "shared".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        assert_ne!(a, b);
        ready(<Mock as Guest>::say(b, "ranking-say".into(), IN2.into())).unwrap();
        assert!(matches!(
            ready(<Mock as Guest>::say(a, "ranking-say".into(), IN2.into())),
            Err(Error::NotOwner)
        ));
    }
    #[test]
    fn ac_s245_key_and_input_limits() {
        setup();
        let long = "k".repeat(257);
        assert!(matches!(
            ready(<Mock as Guest>::start(
                long.clone(),
                "rater".into(),
                "{}".into(),
                IN1.into()
            )),
            Err(Error::TooLarge(256))
        ));
        let a = ready(<Mock as Guest>::start(
            "start".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        assert!(matches!(
            ready(<Mock as Guest>::say(a.clone(), long, IN2.into())),
            Err(Error::TooLarge(256))
        ));
        assert!(matches!(
            ready(<Mock as Guest>::say(a, "say".into(), "x".repeat(262145))),
            Err(Error::TooLarge(262144))
        ));
    }
    #[test]
    fn ac_s245_start_begins_with_user_message_and_running_turn() {
        setup();
        let a = ready(<Mock as Guest>::start(
            "start".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        let entries = ready(<Mock as Guest>::read(a, 0, None, 64))
            .unwrap()
            .entries;
        let entries: Vec<serde_json::Value> = entries
            .iter()
            .map(|e| serde_json::from_str(e).unwrap())
            .collect();
        assert_eq!(entries[0]["body"]["role"], "user");
        assert_eq!(entries[0]["body"]["content"][0]["text"], "item-1");
        assert_eq!(entries[1]["body"]["state"], "running");
        assert_eq!(entries[2]["body"]["role"], "agent");
        assert_eq!(entries[3]["body"]["state"], "idle");
    }
    #[test]
    fn polish_s239_list_pages_by_position_and_refuses_zero() {
        setup();
        for n in 1..=12 {
            ready(<Mock as Guest>::start(
                format!("k{n}"),
                "rater".into(),
                "{}".into(),
                IN1.into(),
            ))
            .unwrap();
        }
        let ids = ready(<Mock as Guest>::list(Some("mock-2".into()), 20)).unwrap();
        assert_eq!(ids.len(), 10);
        assert_eq!(ids[0].id, "mock-3");
        assert_eq!(ids[7].id, "mock-10");
        assert!(ready(<Mock as Guest>::list(Some("missing".into()), 20))
            .unwrap()
            .is_empty());
        assert!(matches!(
            ready(<Mock as Guest>::list(None, 0)),
            Err(Error::Refused(_))
        ));
    }
    #[test]
    fn ac_s245_empty_role_names_role() {
        fake::reset();
        assert_eq!(
            <Mock as ScriptGuest>::install("".into(), "[]".into(), "[]".into(), false),
            Err("role must not be empty".into())
        );
    }
    #[test]
    fn polish_s239_unknown_role_uses_profile_field() {
        setup();
        let err = ready(<Mock as Guest>::start(
            "k".into(),
            "unknown".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap_err();
        assert!(matches!(err, Error::Refused(ref refusals) if refusals[0].field == "profile"));
    }
    fn entries(id: &str) -> Vec<serde_json::Value> {
        ready(<Mock as Guest>::read(id.into(), 0, None, 64))
            .unwrap()
            .entries
            .iter()
            .map(|e| serde_json::from_str(e).unwrap())
            .collect()
    }
    #[test]
    fn ac_s287_say_writes_user_message_and_running_turn_like_the_kernel() {
        setup();
        let a = ready(<Mock as Guest>::start(
            "s".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        assert_eq!(
            ready(<Mock as Guest>::say(a.clone(), "k".into(), IN2.into())).unwrap(),
            5
        );
        let es = entries(&a);
        let shape: Vec<String> = es
            .iter()
            .map(|e| match e["kind"].as_str().unwrap() {
                "message" => e["body"]["role"].as_str().unwrap().to_string(),
                _ => e["body"]["state"].as_str().unwrap().to_string(),
            })
            .collect();
        assert_eq!(
            shape,
            ["user", "running", "agent", "idle", "user", "running", "agent", "idle"]
        );
        assert_eq!(
            es[4]["body"],
            serde_json::json!({"role":"user","content":[{"type":"text","text":"item-2"}]})
        );
    }
    #[test]
    fn ac_s287_non_array_input_is_one_text_block_like_the_kernel() {
        // A JSON string is valid script subject but not content blocks: the kernel's
        // user_content wraps the raw input as one text block.
        fake::reset();
        for subject in [r#""hello""#, r#""more""#] {
            <Mock as ScriptGuest>::install("rater".into(), subject.into(), "[]".into(), false)
                .unwrap();
        }
        fake::who("local/rating");
        let a = ready(<Mock as Guest>::start(
            "s".into(),
            "rater".into(),
            "{}".into(),
            "\"hello\"".into(),
        ))
        .unwrap();
        ready(<Mock as Guest>::say(
            a.clone(),
            "k".into(),
            "\"more\"".into(),
        ))
        .unwrap();
        let es = entries(&a);
        assert_eq!(
            es[0]["body"]["content"],
            serde_json::json!([{"type":"text","text":"\"hello\""}])
        );
        assert_eq!(
            es[4]["body"]["content"],
            serde_json::json!([{"type":"text","text":"\"more\""}])
        );
    }
    #[test]
    fn regress_s287_raw_text_subject_installs_and_is_one_text_block() {
        // F1.1 (S287 r1): S287-2 acceptance 2 is raw `hello`, not the JSON string "hello".
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), "hello".into(), "[]".into(), false).unwrap();
        fake::who("local/rating");
        let a = ready(<Mock as Guest>::start(
            "s".into(),
            "rater".into(),
            "{}".into(),
            "hello".into(),
        ))
        .unwrap();
        ready(<Mock as Guest>::say(a.clone(), "k".into(), "hello".into())).unwrap();
        let es = entries(&a);
        let text = serde_json::json!([{"type":"text","text":"hello"}]);
        assert_eq!(es[0]["body"]["content"], text);
        assert_eq!(es[4]["body"]["content"], text);
    }
    #[test]
    fn ac_s287_start_refuses_input_over_262144_bytes() {
        setup();
        assert!(matches!(
            ready(<Mock as Guest>::start(
                "s".into(),
                "rater".into(),
                "{}".into(),
                "x".repeat(262145)
            )),
            Err(Error::TooLarge(262144))
        ));
    }
    #[test]
    fn adv_s239_say_key_after_delete_is_kept() {
        setup();
        let a = ready(<Mock as Guest>::start(
            "k".into(),
            "rater".into(),
            "{}".into(),
            IN1.into(),
        ))
        .unwrap();
        let n = ready(<Mock as Guest>::say(a.clone(), "more".into(), IN2.into())).unwrap();
        ready(<Mock as Guest>::delete(a.clone())).unwrap();
        assert_eq!(
            ready(<Mock as Guest>::say(a, "more".into(), IN2.into())).unwrap(),
            n
        );
    }
}
