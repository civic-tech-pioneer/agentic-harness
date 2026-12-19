//! Unchecked Claude Code provider: one host resource per opaque provider session.
wit_bindgen::generate!({ path: "../wit", world: "claude-code", generate_all });

use exports::mods::claude_code::sessions::{Guest, Started};
use futures::channel::oneshot;
use futures::future::{Either, select};
use std::collections::BTreeMap;
use std::future::Future;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use watane::host::agent_tools::{self, Toolset};
use watane::host::claude_session::Session;
use watane::host::claude_types::{BadLaunch, Decision, End, Progress, SessionError, StartError};
use wit_bindgen::rt::async_support::{StreamReader, spawn_local};

const KERNEL: &str = match option_env!("AGENT_KERNEL_IDENTITY") {
    Some(identity) => identity,
    None => "local/agent",
};
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
struct HeldSession {
    session: Session,
    _tools: Option<Toolset>,
}
impl Deref for HeldSession {
    type Target = Session;
    fn deref(&self) -> &Session {
        &self.session
    }
}
static SESSIONS: LazyLock<Mutex<BTreeMap<String, Arc<HeldSession>>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
// A nested caller may drop start after the host session exists but before its id is delivered.
// The watcher stays in that start task until events or an explicit interrupt takes over.
static START_WATCHES: LazyLock<Mutex<BTreeMap<String, oneshot::Sender<()>>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static CONSENTS: LazyLock<Mutex<BTreeMap<String, Option<String>>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

struct ConsentGuard(String);
impl Drop for ConsentGuard {
    fn drop(&mut self) {
        CONSENTS.lock().unwrap().remove(&self.0);
    }
}

fn note_consent(request: &str, what: String) {
    if let Some(slot) = CONSENTS.lock().unwrap().get_mut(request) {
        *slot = Some(what);
    }
}

fn consent_for(who: &str, request: &str) -> Option<String> {
    is_kernel(who)
        .then(|| CONSENTS.lock().unwrap().get(request).cloned().flatten())
        .flatten()
}

async fn until_cancel<T>(
    work: impl Future<Output = T>,
    cancel: impl Future<Output = ()>,
) -> Option<T> {
    futures::pin_mut!(work, cancel);
    match select(work, cancel).await {
        Either::Left((value, _)) => Some(value),
        Either::Right(_) => None,
    }
}

fn disarm_start_watch(id: &str) {
    if let Some(disarm) = START_WATCHES.lock().unwrap().remove(id) {
        let _ = disarm.send(());
    }
}

fn watch_start(id: &str) {
    let (disarm, ready) = oneshot::channel();
    START_WATCHES.lock().unwrap().insert(id.to_string(), disarm);
    let id = id.to_string();
    drop(spawn_local(async move {
        if until_cancel(ready, watane::host::caller::on_cancel())
            .await
            .is_none()
        {
            // Even if this cancelled call refuses interrupt, dropping the owned host resource
            // closes the Claude session through watane's resource destructor.
            let session = SESSIONS.lock().unwrap().remove(&id);
            if let Some(session) = session {
                let _ = session.interrupt().await;
            }
        }
        START_WATCHES.lock().unwrap().remove(&id);
    }));
}

fn is_kernel(identity: &str) -> bool {
    identity.as_bytes() == KERNEL.as_bytes()
}

fn owner() -> bool {
    watane::host::caller::identity().is_ok_and(|identity| is_kernel(&identity))
}

fn session(id: &str) -> Result<Arc<HeldSession>, SessionError> {
    if !owner() {
        return Err(SessionError::NotOwner);
    }
    SESSIONS
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or(SessionError::NotYours)
}

const SHELL_TOOLS: [&str; 3] = ["Bash", "WebFetch", "WebSearch"];

fn wants_shell(launch: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(launch)
        .ok()
        .as_ref()
        .and_then(|doc| doc.get("tools"))
        .and_then(|tools| tools.as_array())
        .is_some_and(|tools| {
            tools.iter().any(|tool| {
                tool.as_str()
                    .is_some_and(|name| SHELL_TOOLS.contains(&name))
            })
        })
}

fn input_text(input: &str) -> Option<String> {
    let text = match serde_json::from_str::<serde_json::Value>(input) {
        Ok(serde_json::Value::Array(blocks)) => blocks
            .iter()
            .filter(|block| block.get("type").and_then(|value| value.as_str()) == Some("text"))
            .filter_map(|block| block.get("text").and_then(|value| value.as_str()))
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => input.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

fn bad_input(error: SessionError) -> StartError {
    StartError::BadLaunch(BadLaunch {
        field: "input".into(),
        reason: format!("{error:?}"),
    })
}

struct EndItem {
    cause: &'static str,
    message: String,
}

fn end_cause(end: Result<(), End>) -> EndItem {
    match end {
        Ok(()) | Err(End::Closed) => EndItem {
            cause: "closed",
            message: String::new(),
        },
        Err(End::Cancelled) => EndItem {
            cause: "cancelled",
            message: String::new(),
        },
        Err(End::Gone) => EndItem {
            cause: "gone",
            message: String::new(),
        },
        Err(End::Mismatch(field)) => EndItem {
            cause: "mismatch",
            message: field,
        },
        Err(End::NoBinary) => EndItem {
            cause: "no-binary",
            message: String::new(),
        },
        Err(End::Version(need)) => EndItem {
            cause: "version",
            message: format!("found {}; need {}", need.found, need.need),
        },
        Err(End::ConsentRefused(what)) => EndItem {
            cause: "consent-refused",
            message: what,
        },
        Err(End::Failed(message)) => EndItem {
            cause: "failed",
            message,
        },
    }
}

fn end_item(end: &EndItem) -> Vec<u8> {
    serde_json::json!({"type":"provider-ended","cause":end.cause,"message":end.message})
        .to_string()
        .into_bytes()
}

fn error_item(code: &str, message: &str) -> Vec<u8> {
    serde_json::json!({"type":"error","code":code,"message":message})
        .to_string()
        .into_bytes()
}

fn not_owner_item() -> Vec<u8> {
    error_item("not-owner", "caller is not the kernel")
}

fn one_item(item: Vec<u8>) -> StreamReader<Vec<u8>> {
    let (mut writer, reader) = wit_stream::new();
    drop(spawn_local(async move {
        let _ = writer.write_one(item).await;
    }));
    reader
}

struct Mod;

fn watch_progress(request: &str, mut progress: StreamReader<Progress>) {
    let request = request.to_owned();
    drop(spawn_local(async move {
        while let Some(Progress::ConsentPending(what)) = progress.next().await {
            note_consent(&request, what);
        }
    }));
}

async fn start_host(
    request: &str,
    launch: &str,
    toolsets: Vec<String>,
) -> Result<(Session, Option<String>, Option<Toolset>), StartError> {
    if toolsets.is_empty() {
        let (progress, session) = if wants_shell(launch) {
            let starting = watane::host::claude_code_shell::start(launch)?;
            (starting.progress, starting.session)
        } else {
            let starting = watane::host::claude_code::start(launch)?;
            (starting.progress, starting.session)
        };
        watch_progress(request, progress);
        let session = until_cancel(async { session.await }, watane::host::caller::on_cancel())
            .await
            .ok_or(StartError::Gone)??;
        return Ok((session, None, None));
    }
    let opening = agent_tools::open(&toolsets)
        .map_err(|error| StartError::Failed(format!("toolsets: {error:?}")))?;
    watch_progress(request, opening.progress);
    let tools = until_cancel(
        async { opening.toolset.await },
        watane::host::caller::on_cancel(),
    )
    .await
    .ok_or(StartError::Gone)?
    .map_err(|error| StartError::Failed(format!("toolsets: {error:?}")))?;
    let identified = if wants_shell(launch) {
        let starting = watane::host::claude_code_shell::start_with_tools(launch, &tools)?;
        watch_progress(request, starting.progress);
        until_cancel(
            async { starting.session.await },
            watane::host::caller::on_cancel(),
        )
        .await
        .ok_or(StartError::Gone)??
    } else {
        let starting = watane::host::claude_code::start_with_tools(launch, &tools)?;
        watch_progress(request, starting.progress);
        until_cancel(
            async { starting.session.await },
            watane::host::caller::on_cancel(),
        )
        .await
        .ok_or(StartError::Gone)??
    };
    Ok((identified.session, Some(identified.identity), Some(tools)))
}

impl Guest for Mod {
    async fn start(
        request: String,
        launch: String,
        input: String,
        toolsets: Vec<String>,
    ) -> Result<Started, StartError> {
        if !owner() {
            return Err(StartError::NotOwner);
        }
        CONSENTS.lock().unwrap().insert(request.clone(), None);
        let _consent_guard = ConsentGuard(request.clone());
        async {
            let (session, identity, tools) = start_host(&request, &launch, toolsets).await?;
            if let Some(text) = input_text(&input) {
                match until_cancel(session.say(text), watane::host::caller::on_cancel()).await {
                    Some(Ok(())) => {}
                    Some(Err(error)) => {
                        let _ = session.interrupt().await;
                        return Err(bad_input(error));
                    }
                    None => {
                        let _ = session.interrupt().await;
                        return Err(StartError::Gone);
                    }
                }
            }
            if watane::host::caller::cancelled() {
                let _ = session.interrupt().await;
                return Err(StartError::Gone);
            }
            let id = format!("p{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
            SESSIONS.lock().unwrap().insert(
                id.clone(),
                Arc::new(HeldSession {
                    session,
                    _tools: tools,
                }),
            );
            watch_start(&id);
            if watane::host::caller::cancelled() {
                let session = SESSIONS.lock().unwrap().remove(&id);
                disarm_start_watch(&id);
                if let Some(session) = session {
                    let _ = session.interrupt().await;
                }
                return Err(StartError::Gone);
            }
            Ok(Started {
                session: id,
                direct: true,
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

    async fn events(id: String) -> StreamReader<Vec<u8>> {
        if !owner() {
            return one_item(not_owner_item());
        }
        let Ok(session) = session(&id) else {
            return one_item(error_item("unknown-session", ""));
        };
        let Ok((mut host_events, ended)) = session.events() else {
            SESSIONS.lock().unwrap().remove(&id);
            disarm_start_watch(&id);
            return one_item(error_item("gone", ""));
        };
        disarm_start_watch(&id);
        let (mut writer, reader) = wit_stream::new();
        drop(spawn_local(async move {
            use futures::future::{Either, select};
            loop {
                let next = host_events.next();
                let cancel = watane::host::caller::on_cancel();
                futures::pin_mut!(next, cancel);
                match select(next, cancel).await {
                    Either::Left((Some(item), _)) => {
                        if writer.write_one(item).await.is_some() {
                            let _ = session.interrupt().await;
                            break;
                        }
                    }
                    Either::Left((None, _)) => {
                        if writer
                            .write_one(end_item(&end_cause(ended.await)))
                            .await
                            .is_some()
                        {
                            let _ = session.interrupt().await;
                        }
                        break;
                    }
                    Either::Right(_) => {
                        let _ = session.interrupt().await;
                        break;
                    }
                }
            }
            SESSIONS.lock().unwrap().remove(&id);
            disarm_start_watch(&id);
        }));
        reader
    }

    async fn say(id: String, content: String) -> Result<(), SessionError> {
        session(&id)?.say(content).await
    }

    async fn answer(id: String, ask: String, d: Decision) -> Result<(), SessionError> {
        session(&id)?.answer(ask, d).await
    }

    async fn interrupt(id: String) -> Result<(), SessionError> {
        let result = session(&id)?.interrupt().await;
        if result.is_ok() {
            disarm_start_watch(&id);
        }
        result
    }

    async fn compact(id: String) -> Result<(), SessionError> {
        session(&id)?.compact().await
    }
}

export!(Mod);

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::Cell;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    struct Never<'a>(&'a Cell<bool>);
    impl Future for Never<'_> {
        type Output = ();
        fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
            Poll::Pending
        }
    }
    impl Drop for Never<'_> {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    #[test]
    fn cancelled_start_drops_the_pending_host_future() {
        let dropped = Cell::new(false);
        let result =
            futures::executor::block_on(until_cancel(Never(&dropped), futures::future::ready(())));
        assert!(result.is_none());
        assert!(dropped.get());
    }

    #[test]
    fn completed_start_wins_before_cancellation() {
        let result = futures::executor::block_on(until_cancel(
            futures::future::ready(7),
            futures::future::pending(),
        ));
        assert_eq!(result, Some(7));
    }

    #[test]
    fn ac1_exact_kernel_identity() {
        assert!(is_kernel(KERNEL));
        for identity in ["", "page", "host", "local/agents", "local/agent "] {
            if identity != KERNEL {
                assert!(!is_kernel(identity));
            }
        }
    }

    #[test]
    fn ac1_consent_is_kernel_only_and_cancel_clears_the_entry() {
        let request = "ac1-consent-cancel";
        CONSENTS.lock().unwrap().insert(request.into(), None);
        let guard = ConsentGuard(request.into());
        note_consent(request, "workspace".into());
        assert_eq!(consent_for(KERNEL, request).as_deref(), Some("workspace"));
        assert_eq!(consent_for("local/other", request), None);
        drop(guard);
        note_consent(request, "late workspace".into());
        assert_eq!(consent_for(KERNEL, request), None);
    }

    #[test]
    fn ac2_shell_grant_only_for_shell_and_web_tools() {
        for tool in SHELL_TOOLS {
            assert!(wants_shell(&format!(r#"{{"tools":["Read","{tool}"]}}"#)));
        }
        for launch in [
            r#"{"tools":["Read","Write"]}"#,
            r#"{"tools":"Bash"}"#,
            "bad JSON",
        ] {
            assert!(!wants_shell(launch));
        }
    }

    #[test]
    fn ac2_initial_text_is_one_message() {
        assert_eq!(
            input_text(
                r#"[{"type":"text","text":"a"},{"type":"image"},{"type":"text","text":"b"}]"#
            )
            .as_deref(),
            Some("a\n\nb")
        );
        assert_eq!(input_text("[]"), None);
        assert_eq!(input_text("plain").as_deref(), Some("plain"));
    }

    #[test]
    fn ac1_unauthorized_events_carry_not_owner() {
        let item: serde_json::Value = serde_json::from_slice(&not_owner_item()).unwrap();
        assert_eq!(
            item,
            serde_json::json!({"type":"error","code":"not-owner","message":"caller is not the kernel"})
        );
    }

    #[test]
    fn ac3_host_end_codes_and_details_reach_final_item() {
        use watane::host::claude_types::VersionNeed;
        let cases = [
            (Ok(()), "closed", ""),
            (Err(End::Closed), "closed", ""),
            (Err(End::Cancelled), "cancelled", ""),
            (Err(End::Gone), "gone", ""),
            (
                Err(End::Mismatch("launch.tools".into())),
                "mismatch",
                "launch.tools",
            ),
            (Err(End::NoBinary), "no-binary", ""),
            (
                Err(End::Version(VersionNeed {
                    found: "1.2".into(),
                    need: "2.0".into(),
                })),
                "version",
                "found 1.2; need 2.0",
            ),
            (
                Err(End::ConsentRefused("workspace".into())),
                "consent-refused",
                "workspace",
            ),
            (
                Err(End::Failed("host detail: timeout".into())),
                "failed",
                "host detail: timeout",
            ),
        ];
        for (end, cause, message) in cases {
            let item: serde_json::Value =
                serde_json::from_slice(&end_item(&end_cause(end))).unwrap();
            assert_eq!(
                item,
                serde_json::json!({"type":"provider-ended","cause":cause,"message":message})
            );
        }
    }

    #[test]
    fn ac4_unknown_and_lost_sessions_have_one_in_band_error_item() {
        for (code, message) in [("unknown-session", ""), ("gone", "")] {
            let item: serde_json::Value =
                serde_json::from_slice(&error_item(code, message)).unwrap();
            assert_eq!(
                item,
                serde_json::json!({"type":"error","code":code,"message":message})
            );
        }
    }
}
