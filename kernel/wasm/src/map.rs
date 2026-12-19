//! The host-independent mappings between the crate's types and the WIT's (AC4, AC5, AC6).

use crate::exports::mods::agent0_2_1::manage as m;
use crate::exports::mods::agent0_2_1::sessions as wit;
use crate::exports::mods::agent0_2_1::skill_manage as sm;
use crate::mods::agent0_2_0::skill_offers as so;
use crate::watane::host::{agent_access, agent_tools, claude_types};
use agent_kernel::manage::{ClientInfo, Standing, StoredProfile};
use agent_kernel::offers::OfferInfo;
use agent_kernel::{Host, Kernel, KernelError, Outcome, Refusal, SinkOutcome, State, StreamError};
use serde_json::Value;

pub fn access_question(q: agent_kernel::manage::AccessQuestion) -> agent_access::Question {
    use agent_kernel::manage::AccessQuestion as Q;
    match q {
        Q::Manage => agent_access::Question::Manage,
        Q::Allow {
            client,
            profile,
            reach,
        } => agent_access::Question::Allow((client, profile, reach)),
        Q::Store { profile, text } => agent_access::Question::Store((profile, text)),
        Q::Remove { profile } => agent_access::Question::Remove(profile),
        Q::SkillStore { name, text } => agent_access::Question::SkillStore((name, text)),
        Q::SkillRemove { name } => agent_access::Question::SkillRemove(name),
    }
}

pub fn skill_answer_collect(
    result: Result<Vec<agent_kernel::skill_offers::OfferedSkill>, KernelError>,
) -> (
    Vec<agent_kernel::skill_offers::OfferedSkill>,
    Option<String>,
) {
    match result {
        Ok(skills) => (skills, None),
        Err(error) => (Vec::new(), Some(error.to_string())),
    }
}

/// Host channel and durable claim used by owner-reader.attach. Kept in this
/// host-independent module so owner isolation is checked without a page shim.
pub fn attachment_key(owner: &str) -> String {
    format!("sessions/owner/{owner}")
}
pub fn attachment_state_key(owner: &str) -> String {
    format!("reader/{owner}")
}

/// Finish only the durable page drive owned by this claim. Refresh the host snapshot
/// before comparing it: another invocation may have committed a replacement.
pub fn finish_page_drive_claim(
    claim: &str,
    clear_local: impl FnOnce(),
    commit: impl FnOnce() -> bool,
    stored_claim: impl FnOnce() -> Option<String>,
    delete: impl FnOnce(),
) -> bool {
    clear_local();
    if !commit() || stored_claim().as_deref() != Some(claim) {
        return false;
    }
    delete();
    true
}

/// One pending provider-start poll and its heartbeat/Stop checkpoint hook.
pub async fn start_tick<R, E>(
    ready: impl std::future::Future<Output = R> + Unpin,
    tick: impl std::future::Future<Output = ()> + Unpin,
    on_tick: impl FnOnce() -> Result<(), E>,
) -> Result<Option<R>, E> {
    match futures::future::select(ready, tick).await {
        futures::future::Either::Left((result, _)) => Ok(Some(result)),
        futures::future::Either::Right(_) => {
            on_tick()?;
            Ok(None)
        }
    }
}

pub fn role_answer(answer: agent_kernel::RoleAnswer) -> wit::RoleAnswer {
    wit::RoleAnswer {
        session: answer.session,
        turn: answer.turn,
        answer: answer.answer,
    }
}

pub fn role_failure(failure: agent_kernel::RoleFailure) -> wit::RoleError {
    use agent_kernel::RoleFailure as F;
    match failure {
        F::NotAllowed(cause) => wit::RoleError::NotAllowed(cause),
        F::Refused(cause) => wit::RoleError::Refused(cause),
        F::Unavailable(cause) => wit::RoleError::Unavailable(cause),
        F::Failed(cause) => wit::RoleError::Failed(cause),
        F::Unreadable(cause) => wit::RoleError::Unreadable(cause),
    }
}

pub fn role_drive_error(error: wit::Error) -> agent_kernel::RoleFailure {
    use wit::Error;
    match error {
        Error::Backend(cause) => agent_kernel::RoleFailure::from_backend_cause(cause),
        Error::Refused(refusals) => {
            agent_kernel::RoleFailure::Failed(drive_error_cause(&Error::Refused(refusals)))
        }
        Error::Quota => agent_kernel::RoleFailure::Unavailable("quota".into()),
        other => agent_kernel::RoleFailure::Failed(format!("{other:?}")),
    }
}

pub fn role_step_error(error: KernelError) -> wit::RoleError {
    role_failure(agent_kernel::RoleFailure::from_kernel(error))
}

// Legacy host-stream mappings remain for registered native fixture assertions while the
// direct-stream adapter replaces their call sites. These are local types, not 0.2 WIT imports.
pub mod streams {
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum StreamError {
        NotYours,
        UnknownStream,
        Full,
        TooLarge,
    }
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct VersionNeed {
        pub found: String,
        pub need: String,
    }
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Outcome {
        Closed,
        Cancelled,
        Lagging,
        Replaced,
        ConsumerFailed,
        IdleTimeout,
        Gone,
        Mismatch(String),
        NoBinary,
        Version(VersionNeed),
        ConsentRefused(String),
        NoApp,
        NoAccount,
        Failed(String),
    }
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum SinkOutcome {
        Taken,
        Defer,
    }
}

/// `stored-profile` of 2.3, field for field (`gone`: #155, S170).
pub fn stored_profile(p: StoredProfile) -> m::StoredProfile {
    m::StoredProfile {
        name: p.name,
        digest: p.digest,
        rev: p.rev,
        bytes: p.bytes,
        offer: p.offer,
        stale: p.stale,
        gone: p.gone,
    }
}

/// `client-info` of 2.3, field for field.
pub fn client_info(c: ClientInfo) -> m::ClientInfo {
    m::ClientInfo {
        identity: c.identity,
        allowed: c
            .allowed
            .into_iter()
            .map(|a| m::Allowed {
                profile: a.profile,
                digest: a.digest,
                standing: match a.standing {
                    Standing::Current => m::Standing::Current,
                    Standing::Changed => m::Standing::Changed,
                    Standing::Stale => m::Standing::Stale,
                },
            })
            .collect(),
        asking: c.asking,
    }
}

/// `offer-info` of 2.3, field for field.
pub fn offer_info(o: OfferInfo) -> m::OfferInfo {
    m::OfferInfo {
        name: o.name,
        description: o.description,
        digest: o.digest,
        bytes: o.bytes,
        adopted_as: o.adopted_as,
    }
}

/// Whether `stream/<s>` is one of the kernel's access questions or its lease (9.10): the host's
/// `agent-access` stream, whose items are answers, never provider lines.
pub fn is_access<S: State, H: Host>(k: &mut Kernel<S, H>, stream: &str) -> bool {
    k.state
        .get(&format!("stream/{stream}"))
        .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
        .and_then(|v| v.get("kind").and_then(Value::as_str).map(str::to_owned))
        .as_deref()
        == Some("access")
}

/// `stream-sink.items` (2.1): an access stream's items go to the answers of 9.10, each body read
/// as JSON (an unreadable body is dropped, as any body but `{"type":"granted"}` is), and the batch
/// is taken; every other stream goes the provider path.
pub fn sink_items<S: State, H: Host>(
    k: &mut Kernel<S, H>,
    stream: &str,
    batch: Vec<(u64, Vec<u8>)>,
) -> Result<SinkOutcome, KernelError> {
    if is_access(k, stream) {
        for (_, body) in batch {
            if let Ok(item) = serde_json::from_slice::<Value>(&body) {
                k.manage_on_item(stream, &item);
            }
        }
        return Ok(SinkOutcome::Taken);
    }
    k.provider_lines(stream, batch).map(|c| c.value)
}

/// `stream-sink.ended` (2.1): an access stream's end goes to 9.10, any other to the provider path.
pub fn sink_ended<S: State, H: Host>(
    k: &mut Kernel<S, H>,
    stream: &str,
    cause: Option<String>,
) -> Result<(), KernelError> {
    if is_access(k, stream) {
        k.manage_on_ended(stream);
        return Ok(());
    }
    k.provider_ended_with(stream, cause).map(|_| ())
}

/// The refusal of the WIT, field for field.
pub fn refusal(r: Refusal) -> wit::Refusal {
    wit::Refusal {
        field: r.field,
        backend: r.backend,
        model: r.model,
        reason: r.reason,
    }
}

/// `KernelError` to the `error` variant of 2.3, one case to one.
pub fn error(e: KernelError) -> wit::Error {
    match e {
        KernelError::State(error) => match error {
            agent_kernel::state::StateError::TooLarge(limit) => wit::Error::TooLarge(limit as u64),
            other => wit::Error::Backend(format!("state: {other:?}")),
        },
        KernelError::NotOwner => wit::Error::NotOwner,
        KernelError::UnknownSession(_) => wit::Error::UnknownSession,
        KernelError::Refused(list) => wit::Error::Refused(list.into_iter().map(refusal).collect()),
        KernelError::QueueFull => wit::Error::QueueFull,
        KernelError::Quota(_) | KernelError::OwnerSessionLimit(_) => wit::Error::Quota,
        KernelError::Paused(n) => wit::Error::Paused(n),
        KernelError::Backend(m) => wit::Error::Backend(m),
        KernelError::UnknownInput(_) => wit::Error::UnknownInput,
        KernelError::UnknownAllow(_) => wit::Error::UnknownAllow,
        KernelError::Behind(n) => wit::Error::Behind(n),
        KernelError::TooLarge(n) => wit::Error::TooLarge(n),
        KernelError::Busy(_) | KernelError::Capacity(_) => wit::Error::Busy,
    }
}

/// Stable caller-facing cause for a driven failure, including access revoked mid-turn.
pub fn drive_error_cause(error: &wit::Error) -> String {
    match error {
        wit::Error::Refused(refusals) => format!(
            "access-refused: {}",
            refusals
                .iter()
                .map(|r| format!("{}: {}", r.field, r.reason))
                .collect::<Vec<_>>()
                .join("; ")
        ),
        wit::Error::Backend(cause) => cause.clone(),
        other => format!("{other:?}"),
    }
}

/// A direct attach stream's first item when the snapshot is refused (2.3, 9.4).
/// Behind carries the replay high-water mark so the client can page before retrying.
pub fn attach_error(error: KernelError) -> Value {
    match error {
        KernelError::Behind(through) => serde_json::json!({
            "type": "error",
            "code": "behind",
            "message": "Read pages before attaching",
            "through": through,
        }),
        other => serde_json::json!({
            "type": "error",
            "code": other.code(),
            "message": other.to_string(),
        }),
    }
}

/// The host's `stream-error` to the crate's.
pub fn stream_error(e: streams::StreamError) -> StreamError {
    match e {
        streams::StreamError::NotYours => StreamError::NotYours,
        streams::StreamError::UnknownStream => StreamError::UnknownStream,
        streams::StreamError::Full => StreamError::Full,
        streams::StreamError::TooLarge => StreamError::TooLarge,
    }
}

/// The three outcomes a producer's `close` may pass (host 19.1).
pub fn outcome(o: Outcome) -> streams::Outcome {
    match o {
        Outcome::Closed => streams::Outcome::Closed,
        Outcome::Replaced => streams::Outcome::Replaced,
        Outcome::Lagging => streams::Outcome::Lagging,
    }
}

pub fn sink_outcome(o: SinkOutcome) -> streams::SinkOutcome {
    match o {
        SinkOutcome::Taken => streams::SinkOutcome::Taken,
        SinkOutcome::Defer => streams::SinkOutcome::Defer,
    }
}

/// A provider's `start-error` as the crate's `Err(cause)` (TECHNICAL 2.1): the case in kebab-case,
/// `bad-launch` with its field and reason.
pub fn start_error(e: claude_types::StartError) -> String {
    use claude_types::StartError as E;
    match e {
        E::BadLaunch(b) => format!("bad-launch: {}: {}", b.field, b.reason),
        E::Destination => "destination".into(),
        E::ForbiddenHeader(_) => "forbidden-header".into(),
        E::TooLarge => "too-large".into(),
        E::NotOwner => "not-owner".into(),
        E::NotDirect => "not-direct".into(),
        E::Gone => "gone".into(),
        E::Mismatch(cause) => format!("mismatch({cause})"),
        E::NoBinary => "no-binary".into(),
        E::Version(v) => format!("version {} < {}", v.found, v.need),
        E::ConsentRefused(cause) => format!("consent-refused({cause})"),
        E::Failed(cause) => format!("failed: {cause}"),
        E::Refused(code) => format!("refused({code:?})"),
    }
}

/// An `agent-tools` error as the crate's `Err(cause)`: the case in kebab-case, with its text for
/// `consent-pending` and `consent-refused`.
pub fn tools_error(e: agent_tools::ToolsError) -> String {
    use agent_tools::ToolsError as E;
    match e {
        E::NotGranted => "not-granted".into(),
        E::UnknownTool => "unknown-tool".into(),
        E::NotYours => "not-yours".into(),
        E::ConsentRefused(what) => format!("consent-refused({what})"),
        E::Cancelled => "cancelled".into(),
        E::Refused(code) => format!("refused({code:?})"),
    }
}

/// An `answer` decision (2.3's table) as the WIT `decision`: `allow` takes the changed `input`
/// as JSON text, `deny` its reason (empty when absent); `{"none":true}` is a check's `none`.
pub fn decision(d: &Value) -> claude_types::Decision {
    use claude_types::Decision as D;
    if d.get("allow") == Some(&Value::Bool(true)) {
        return D::Allow(d.get("input").map(Value::to_string));
    }
    if d.get("deny") == Some(&Value::Bool(true)) {
        let reason = d.get("reason").and_then(Value::as_str).unwrap_or("");
        return D::Deny(reason.to_string());
    }
    D::None
}

/// The `cause` a provider stream's outcome gives `provider_ended_with` (2.1): `None` for `closed`,
/// else the outcome's name.
pub fn ended_cause(o: &streams::Outcome) -> Option<String> {
    use streams::Outcome as O;
    Some(match o {
        O::Closed => return None,
        O::Cancelled => "cancelled".into(),
        O::Lagging => "lagging".into(),
        O::Replaced => "replaced".into(),
        O::ConsumerFailed => "consumer-failed".into(),
        O::IdleTimeout => "idle-timeout".into(),
        O::Gone => "gone".into(),
        O::Mismatch(f) => format!("mismatch({f})"),
        O::NoBinary => "no-binary".into(),
        O::Version(v) => format!("version {} < {}", v.found, v.need),
        O::ConsentRefused(x) => format!("consent-refused({x})"),
        O::NoApp => "no-app".into(),
        O::NoAccount => "no-account".into(),
        O::Failed(t) => format!("failed: {t}"),
    })
}

#[cfg(test)]
mod s170_tests {
    use super::*;
    use agent_kernel::call;
    use agent_kernel::{FakeHost, HostCall, MemState};

    fn host() -> FakeHost {
        FakeHost {
            connection_id: Some("conn-1".into()),
            ..FakeHost::default()
        }
    }
    /// Opens the manager and grants it, each step one wrapper call; gives the state and host back.
    fn leased() -> (MemState, FakeHost) {
        let (r, st, h) = call::run(MemState::new(), host(), |k| k.manage_open("page"));
        assert_eq!(r.unwrap().len(), 6);
        let (r, st, h) = call::run(st, h, |k| {
            sink_items(k, "t1", vec![(1, br#"{"type":"granted"}"#.to_vec())])
        });
        assert!(matches!(r.unwrap(), SinkOutcome::Taken));
        (st, h)
    }

    #[test]
    fn ac4_the_call_host_passes_connection_and_ask_through() {
        let (r, st, h) = call::run(MemState::new(), host(), |k| k.manage_open("page"));
        assert_eq!(
            r.unwrap().len(),
            6,
            "without the forwarding it was not-owner"
        );
        assert!(h
            .calls
            .iter()
            .any(|c| matches!(c, HostCall::AccessAsk { .. })));
        assert!(st.get_keys().iter().any(|k| k == "manage-ask"));
    }

    #[test]
    fn ac4_the_call_host_passes_the_offers_collect_through() {
        let (st, mut h) = leased();
        h.offered_profiles = vec![agent_kernel::manage::OfferedProfile {
            name: "reviewer".into(),
            description: "d".into(),
            profile: r#"{"backend":"openai","model":"gpt-5"}"#.into(),
        }];
        let (r, _, _) = call::run(st, h, |k| k.manage_offers("page", 0, 16));
        let offers: Vec<_> = r.unwrap().into_iter().map(offer_info).collect();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].name, "reviewer");
    }

    #[test]
    fn ac3_an_access_item_is_an_answer_and_its_end_ends_the_lease() {
        let (st, h) = leased();
        let (r, st, h) = call::run(st, h, |k| k.manage_profiles("page", None, 64));
        assert!(r.is_ok(), "the routed grant gave the lease");
        let (r, st, h) = call::run(st, h, |k| sink_ended(k, "t1", None));
        r.unwrap();
        let (r, _, _) = call::run(st, h, |k| k.manage_profiles("page", None, 64));
        assert!(matches!(r, Err(KernelError::NotOwner)));
    }

    #[test]
    fn ac3_an_unreadable_or_other_body_on_an_access_stream_grants_nothing() {
        let (_, st, h) = call::run(MemState::new(), host(), |k| k.manage_open("page"));
        let (r, st, h) = call::run(st, h, |k| {
            sink_items(
                k,
                "t1",
                vec![
                    (1, b"not json".to_vec()),
                    (2, br#"{"type":"refused"}"#.to_vec()),
                ],
            )
        });
        assert!(matches!(r.unwrap(), SinkOutcome::Taken));
        let (r, _, _) = call::run(st, h, |k| k.manage_profiles("page", None, 64));
        assert!(matches!(r, Err(KernelError::NotOwner)));
    }

    #[test]
    fn ac3_a_grant_on_a_stream_that_is_not_an_access_stream_is_never_an_answer() {
        // A provider (or any other) stream carrying the grant body takes the provider path: no lease.
        let (r, st, h) = call::run(MemState::new(), host(), |k| {
            sink_items(k, "p9", vec![(1, br#"{"type":"granted"}"#.to_vec())])
        });
        // The provider path's answer for a stream no session holds (S179-5 AC1).
        let (direct, _, _) = call::run(MemState::new(), host(), |k| {
            k.provider_lines("p9", vec![(1, br#"{"type":"granted"}"#.to_vec())])
                .map(|c| c.value)
        });
        assert_eq!(format!("{r:?}"), format!("{direct:?}"));
        assert!(!st.get_keys().iter().any(|k| k == "manage-lease"));
        let (r, _, _) = call::run(st, h, |k| k.manage_profiles("page", None, 64));
        assert!(matches!(r, Err(KernelError::NotOwner)));
    }

    /// A page session on profile `p`, stored and allowed through the routed answers (S179-5).
    fn page_session() -> (MemState, FakeHost, String) {
        let (st, h) = leased();
        let grant = |st, h, stream: &str| {
            let (r, st, h) = call::run(st, h, |k| {
                sink_items(k, stream, vec![(1, br#"{"type":"granted"}"#.to_vec())])
            });
            assert!(matches!(r.unwrap(), SinkOutcome::Taken));
            (st, h)
        };
        let p = r#"{"mode":"manual","tools":["Read"],"max-turns":20}"#;
        let (r, st, h) = call::run(st, h, |k| k.manage_put_profile("page", "p", p));
        r.unwrap();
        let (st, h) = grant(st, h, "t2");
        let (r, st, h) = call::run(st, h, |k| k.manage_allow("page", "page", "p"));
        r.unwrap();
        let (st, h) = grant(st, h, "t3");
        let (r, st, h) = call::run(st, h, |k| {
            k.start("page", "k1", "p", "{}", r#"[{"type":"text","text":"hi"}]"#)
        });
        (st, h, r.unwrap().value)
    }
    fn record(st: MemState, h: FakeHost, id: &str) -> (agent_kernel::Record, MemState, FakeHost) {
        let mut st = st;
        let rec = agent_kernel::Record::load(&mut st, id).expect("the session's record");
        (rec, st, h)
    }

    #[test]
    fn s179_ac1_a_provider_streams_items_reach_the_provider_path() {
        let (st, h, id) = page_session();
        let (rec, st, h) = record(st, h, &id);
        assert!(rec.claude_uuid.is_none());
        let init = br#"{"type":"system","subtype":"init","session_id":"c0ffee00-0000-4000-8000-000000000001"}"#;
        let (intent, st, h) = call::run(st, h, |k| k.drive_begin("page", &id));
        let turn = intent.unwrap().turn;
        let uuid = agent_kernel::adapters::claude::facts(init)
            .into_iter()
            .find_map(|fact| {
                if let agent_kernel::adapters::claude::Fact::Session(uuid) = fact {
                    Some(uuid)
                } else {
                    None
                }
            })
            .expect("provider init session fact");
        let (r, st, h) = call::run(st, h, |k| {
            k.drive_claude_event_with_owner(
                "page",
                &id,
                turn,
                agent_kernel::ProviderEvent::ClaudeSession(uuid),
                false,
            )
        });
        r.unwrap();
        let (rec, _, _) = record(st, h, &id);
        assert_eq!(
            rec.claude_uuid.as_deref(),
            Some("c0ffee00-0000-4000-8000-000000000001"),
            "the direct provider event did not enter the access answers"
        );
    }

    #[test]
    fn s179_ac1_a_provider_streams_end_reaches_the_provider_path() {
        let (st, h, id) = page_session();
        let (intent, st, h) = call::run(st, h, |k| k.drive_begin("page", &id));
        let turn = intent.unwrap().turn;
        let (rec, st, h) = record(st, h, &id);
        assert!(matches!(rec.turn, agent_kernel::Turn::Running { .. }));
        let (r, st, h) = call::run(st, h, |k| {
            k.drive_end(
                "page",
                &id,
                turn,
                agent_kernel::DriveOutcome::Failed("gone".into()),
            )
        });
        r.unwrap();
        let (rec, _, _) = record(st, h, &id);
        assert!(
            matches!(rec.turn, agent_kernel::Turn::Idle { .. }),
            "the direct provider end ended the turn: {:?}",
            rec.turn
        );
        assert!(!rec.drive_active);
    }

    #[test]
    fn s179_ac2_client_info_maps_each_standing() {
        use agent_kernel::manage::Allowed;
        let a = |p: &str, s| Allowed {
            profile: p.into(),
            digest: format!("d-{p}"),
            standing: s,
        };
        let c = client_info(ClientInfo {
            identity: "local/c".into(),
            allowed: vec![
                a("x", Standing::Current),
                a("y", Standing::Changed),
                a("z", Standing::Stale),
            ],
            asking: vec!["t9".into()],
        });
        assert_eq!(c.identity, "local/c");
        assert_eq!(c.asking, vec!["t9".to_string()]);
        let got: Vec<_> = c
            .allowed
            .iter()
            .map(|x| (x.profile.as_str(), x.digest.as_str(), x.standing))
            .collect();
        assert_eq!(
            got,
            vec![
                ("x", "d-x", m::Standing::Current),
                ("y", "d-y", m::Standing::Changed),
                ("z", "d-z", m::Standing::Stale),
            ]
        );
    }

    #[test]
    fn s179_ac2_offer_info_and_stored_profile_map_field_for_field() {
        let o = offer_info(OfferInfo {
            name: "n".into(),
            description: "d".into(),
            digest: "g".into(),
            bytes: 7,
            adopted_as: vec!["a".into(), "b".into()],
        });
        assert_eq!(
            (
                o.name.as_str(),
                o.description.as_str(),
                o.digest.as_str(),
                o.bytes
            ),
            ("n", "d", "g", 7)
        );
        assert_eq!(o.adopted_as, vec!["a".to_string(), "b".to_string()]);
        let p = stored_profile(StoredProfile {
            name: "n".into(),
            digest: "g".into(),
            rev: 3,
            bytes: 9,
            offer: Some("o".into()),
            stale: true,
            gone: false,
        });
        assert_eq!(
            (
                p.name.as_str(),
                p.digest.as_str(),
                p.rev,
                p.bytes,
                p.offer.as_deref(),
                p.stale,
                p.gone
            ),
            ("n", "g", 3, 9, Some("o"), true, false)
        );
    }

    #[test]
    fn s179_ac2_refusal_maps_field_for_field() {
        let r = refusal(Refusal {
            field: "f".into(),
            backend: "openai".into(),
            model: "m".into(),
            reason: "r".into(),
        });
        assert_eq!(
            (
                r.field.as_str(),
                r.backend.as_str(),
                r.model.as_str(),
                r.reason.as_str()
            ),
            ("f", "openai", "m", "r")
        );
    }

    #[test]
    fn ac5_stored_profile_carries_gone() {
        let (mut st, h) = leased();
        let digest = "a".repeat(64);
        agent_kernel::State::put(
            &mut st,
            "profiles",
            format!(r#"[{{"name":"impl","digest":"{digest}","rev":1,"bytes":2,"offer":{{"name":"impl","digest":"{digest}"}},"gone":true}}]"#)
                .into_bytes(),
        )
        .unwrap();
        let (r, _, _) = call::run(st, h, |k| k.manage_profiles("page", None, 64));
        let rows: Vec<_> = r.unwrap().into_iter().map(stored_profile).collect();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].gone && !rows[0].stale);
        assert_eq!(rows[0].offer.as_deref(), Some("impl"));
    }

    #[test]
    fn ac6_a_client_mod_never_reaches_manage() {
        let (st, h) = leased();
        let before = st.get_keys().to_vec();
        let client = "local/factory";
        let (r, st, h) = call::run(st, h, |k| k.manage_open(client));
        assert!(matches!(r, Err(KernelError::NotOwner)));
        let (r, st, h) = call::run(st, h, |k| k.manage_profiles(client, None, 64));
        assert!(matches!(r, Err(KernelError::NotOwner)));
        let (r, st, _) = call::run(st, h, |k| k.manage_allow(client, client, "x"));
        assert!(matches!(r, Err(KernelError::NotOwner)));
        assert_eq!(st.get_keys(), &before[..], "nothing written");
        assert!(matches!(error(KernelError::NotOwner), wit::Error::NotOwner));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn s576_r1_collect_error_is_not_an_empty_success() {
        use super::{skill_answer_collect, KernelError};
        let (skills, error) = skill_answer_collect(Err(KernelError::Backend("transient".into())));
        assert!(skills.is_empty());
        assert!(error.unwrap().contains("transient"));
    }
    #[test]
    fn s576_ac7_skill_questions_keep_skill_app_words() {
        use super::{access_question, agent_access};
        use agent_kernel::manage::AccessQuestion as Q;
        assert!(
            matches!(access_question(Q::Store { profile: "p".into(), text: "profile".into() }), agent_access::Question::Store((name, text)) if name == "p" && text == "profile")
        );
        assert!(
            matches!(access_question(Q::Remove { profile: "p".into() }), agent_access::Question::Remove(name) if name == "p")
        );
        assert!(
            matches!(access_question(Q::SkillStore { name: "mine".into(), text: "skill".into() }), agent_access::Question::SkillStore((name, text)) if name == "mine" && text == "skill")
        );
        assert!(
            matches!(access_question(Q::SkillRemove { name: "mine".into() }), agent_access::Question::SkillRemove(name) if name == "mine")
        );
    }

    #[test]
    fn s503_agt_f_40_role_drive_error_keeps_typed_quota_and_backend_causes() {
        use super::wit::Error;
        use agent_kernel::RoleFailure;
        assert!(
            matches!(super::role_drive_error(Error::Quota), RoleFailure::Unavailable(c) if c == "quota")
        );
        assert!(
            matches!(super::role_drive_error(Error::Backend("gone".into())), RoleFailure::Unavailable(c) if c == "gone")
        );
        assert!(
            matches!(super::role_drive_error(Error::Backend("no-binary".into())), RoleFailure::Unavailable(c) if c == "no-binary")
        );
        assert!(
            matches!(super::role_drive_error(Error::Backend("other failure".into())), RoleFailure::Failed(c) if c == "other failure")
        );
        assert!(
            matches!(super::role_drive_error(Error::Refused(vec![])), RoleFailure::Failed(c) if c.starts_with("access-refused:"))
        );
        assert!(matches!(
            super::role_drive_error(Error::Busy),
            RoleFailure::Failed(_)
        ));
    }
    #[test]
    fn s503_ac1_stale_page_drive_snapshot_never_deletes_new_claim() {
        use std::cell::{Cell, RefCell};
        let durable = RefCell::new(Some("new".to_string()));
        let snapshot = RefCell::new(Some("old".to_string()));
        let local = Cell::new(true);
        let deleted = Cell::new(false);
        let cancelled = super::finish_page_drive_claim(
            "old",
            || local.set(false),
            || {
                *snapshot.borrow_mut() = durable.borrow().clone();
                true
            },
            || snapshot.borrow().clone(),
            || {
                deleted.set(true);
                *durable.borrow_mut() = None
            },
        );
        assert!(!local.get());
        assert!(
            !deleted.get(),
            "a stale snapshot must not delete the newer drive"
        );
        assert!(!cancelled, "the newer drive keeps its timer");
        assert_eq!(durable.borrow().as_deref(), Some("new"));
    }

    #[test]
    fn s503_ac2_finishing_after_watch_removes_local_claim() {
        use std::cell::Cell;
        let local = Cell::new(true);
        let cancelled = super::finish_page_drive_claim(
            "old",
            || local.set(false),
            || true,
            || None,
            || panic!("no delete"),
        );
        assert!(!local.get());
        assert!(!cancelled);
    }
    #[test]
    fn ac1_matching_page_drive_finish_deletes_claim_and_cancels_timer() {
        use std::cell::{Cell, RefCell};
        let durable = RefCell::new(Some("mine".to_string()));
        let local = Cell::new(true);
        let deleted = Cell::new(false);
        let cancel = super::finish_page_drive_claim(
            "mine",
            || local.set(false),
            || true,
            || durable.borrow().clone(),
            || {
                deleted.set(true);
                *durable.borrow_mut() = None;
            },
        );
        assert!(!local.get());
        assert!(deleted.get());
        assert!(durable.borrow().is_none());
        assert!(cancel, "the caller must cancel this claim's timer");
    }

    #[test]
    fn ac1_failed_refresh_keeps_durable_claim_and_timer() {
        use std::cell::Cell;
        let local = Cell::new(true);
        let read = Cell::new(false);
        let deleted = Cell::new(false);
        let cancel = super::finish_page_drive_claim(
            "mine",
            || local.set(false),
            || false,
            || {
                read.set(true);
                Some("mine".into())
            },
            || deleted.set(true),
        );
        assert!(!local.get());
        assert!(
            !read.get(),
            "a failed refresh cannot trust a stale snapshot"
        );
        assert!(!deleted.get());
        assert!(!cancel);
    }
    #[test]
    fn s480_f1_1_owner_reader_channels_do_not_cross_owners() {
        assert_ne!(
            super::attachment_key("page"),
            super::attachment_key("local/c5client")
        );
        assert_ne!(
            super::attachment_state_key("page"),
            super::attachment_state_key("local/c5client")
        );
    }
    use super::*;

    #[test]
    fn regress_s471_start_wait_ticks_checkpoint_for_stop() {
        let mut stalled = Box::pin(std::future::pending::<()>());
        let mut tick = Box::pin(std::future::ready(()));
        let mut beat = false;
        let result =
            futures::executor::block_on(start_tick(stalled.as_mut(), tick.as_mut(), || {
                beat = true;
                Err("turn stopped: Interrupted")
            }));
        assert!(
            beat,
            "a pending provider start must reach the heartbeat and Stop checkpoint"
        );
        assert_eq!(result, Err("turn stopped: Interrupted"));
    }

    #[test]
    fn review_r2_aborted_role_step_keeps_the_role_error_case() {
        let quota = role_step_error(KernelError::Quota("sessions at their limit".into()));
        assert!(matches!(quota, wit::RoleError::Unavailable(_)), "{quota:?}");
        let capacity = role_step_error(KernelError::Capacity("no session timer".into()));
        assert!(
            matches!(capacity, wit::RoleError::Unavailable(_)),
            "{capacity:?}"
        );
        let key = role_step_error(KernelError::TooLarge(256));
        assert!(matches!(key, wit::RoleError::Refused(_)), "{key:?}");
        let state = role_step_error(KernelError::State(
            agent_kernel::state::StateError::Conflict,
        ));
        assert!(matches!(state, wit::RoleError::Failed(_)), "{state:?}");
    }

    #[test]
    fn ac1_agt_f_58_owner_session_cap_has_stable_role_code() {
        let result = role_step_error(KernelError::OwnerSessionLimit(64));
        assert!(
            matches!(result, wit::RoleError::Unavailable(cause) if cause.starts_with("session-limit: ") && cause.contains("64 stored sessions per owner") && cause.contains("delete"))
        );
    }

    #[test]
    fn ac2_agt_f_58_other_unavailable_causes_lack_session_code() {
        for error in [
            KernelError::Quota("64 MiB per owner".into()),
            KernelError::Quota("this mod's agent sessions are at their limit".into()),
            KernelError::Busy("active sessions".into()),
            KernelError::Capacity("provider slot".into()),
            KernelError::Backend("provider unavailable".into()),
        ] {
            let result = role_step_error(error);
            assert!(
                matches!(result, wit::RoleError::Unavailable(cause) if !cause.starts_with("session-limit:"))
            );
        }
    }

    #[test]
    fn revoked_drive_uses_stable_access_cause() {
        let error = wit::Error::Refused(vec![wit::Refusal {
            field: "profile".into(),
            backend: "openai".into(),
            model: "gpt-5".into(),
            reason: "this client may not use this profile".into(),
        }]);
        assert_eq!(
            drive_error_cause(&error),
            "access-refused: profile: this client may not use this profile"
        );
    }

    #[test]
    fn attach_error_is_an_in_band_item_with_message_and_behind_cursor() {
        assert_eq!(
            attach_error(KernelError::NotOwner),
            serde_json::json!({
                "type": "error",
                "code": "not-owner",
                "message": "not-owner: the caller does not own this session"
            })
        );
        assert_eq!(
            attach_error(KernelError::Behind(200)),
            serde_json::json!({
                "type": "error",
                "code": "behind",
                "message": "Read pages before attaching",
                "through": 200
            })
        );
    }

    #[test]
    fn ac4_error_cases_map_one_to_one() {
        assert!(matches!(error(KernelError::NotOwner), wit::Error::NotOwner));
        assert!(matches!(
            error(KernelError::UnknownSession("s1".into())),
            wit::Error::UnknownSession
        ));
        assert!(matches!(
            error(KernelError::Behind(7)),
            wit::Error::Behind(7)
        ));
        assert!(matches!(
            error(KernelError::Paused(9)),
            wit::Error::Paused(9)
        ));
        assert!(matches!(
            error(KernelError::TooLarge(5)),
            wit::Error::TooLarge(5)
        ));
        assert!(matches!(
            error(KernelError::QueueFull),
            wit::Error::QueueFull
        ));
        assert!(matches!(
            error(KernelError::Quota("q".into())),
            wit::Error::Quota
        ));
        assert!(matches!(
            error(KernelError::Busy("b".into())),
            wit::Error::Busy
        ));
        assert!(matches!(
            error(KernelError::Capacity("provider streams".into())),
            wit::Error::Busy
        ));
        assert!(matches!(
            error(KernelError::UnknownInput(1)),
            wit::Error::UnknownInput
        ));
        assert!(matches!(
            error(KernelError::UnknownAllow("a".into())),
            wit::Error::UnknownAllow
        ));
        match error(KernelError::Backend("x".into())) {
            wit::Error::Backend(m) => assert_eq!(m, "x"),
            _ => panic!("backend"),
        }
        let r = Refusal {
            field: "f".into(),
            backend: "claude".into(),
            model: "m".into(),
            reason: "r".into(),
        };
        match error(KernelError::Refused(vec![r])) {
            wit::Error::Refused(l) => {
                assert_eq!((l[0].field.as_str(), l[0].reason.as_str()), ("f", "r"))
            }
            _ => panic!("refused"),
        }
    }

    #[test]
    fn ac5_outcomes_and_stream_errors_map() {
        assert!(matches!(outcome(Outcome::Closed), streams::Outcome::Closed));
        assert!(matches!(
            outcome(Outcome::Replaced),
            streams::Outcome::Replaced
        ));
        assert!(matches!(
            outcome(Outcome::Lagging),
            streams::Outcome::Lagging
        ));
        assert_eq!(stream_error(streams::StreamError::Full), StreamError::Full);
        assert_eq!(
            stream_error(streams::StreamError::NotYours),
            StreamError::NotYours
        );
        assert_eq!(
            stream_error(streams::StreamError::UnknownStream),
            StreamError::UnknownStream
        );
        assert_eq!(
            stream_error(streams::StreamError::TooLarge),
            StreamError::TooLarge
        );
        assert!(matches!(
            sink_outcome(SinkOutcome::Defer),
            streams::SinkOutcome::Defer
        ));
        assert!(matches!(
            sink_outcome(SinkOutcome::Taken),
            streams::SinkOutcome::Taken
        ));
    }

    #[test]
    fn ac3_start_errors_map_to_their_case_name() {
        use claude_types::{BadLaunch, StartError as E};
        let bad = E::BadLaunch(BadLaunch {
            field: "model".into(),
            reason: "unknown".into(),
        });
        assert_eq!(start_error(bad), "bad-launch: model: unknown");
        assert_eq!(start_error(E::Destination), "destination");
        assert_eq!(
            start_error(E::ForbiddenHeader("x".into())),
            "forbidden-header"
        );
        assert_eq!(start_error(E::TooLarge), "too-large");
        assert_eq!(start_error(E::Gone), "gone");
        assert_eq!(start_error(E::NotOwner), "not-owner");
        assert_eq!(start_error(E::NotDirect), "not-direct");
    }

    #[test]
    fn ac1_tools_errors_map_to_their_case_name() {
        use agent_tools::ToolsError as E;
        assert_eq!(tools_error(E::NotGranted), "not-granted");
        assert_eq!(tools_error(E::NotYours), "not-yours");
        assert_eq!(tools_error(E::UnknownTool), "unknown-tool");
        assert_eq!(tools_error(E::Cancelled), "cancelled");
        assert_eq!(
            tools_error(E::ConsentRefused("shell".into())),
            "consent-refused(shell)"
        );
    }

    #[test]
    fn ac3_decisions_map_as_the_table_of_2_3() {
        use claude_types::Decision as D;
        assert!(matches!(
            decision(&serde_json::json!({"allow": true})),
            D::Allow(None)
        ));
        assert!(matches!(
            decision(&serde_json::json!({"allow": true, "for": "session"})),
            D::Allow(None)
        ));
        match decision(&serde_json::json!({"allow": true, "input": {"a": 1}})) {
            D::Allow(Some(i)) => assert_eq!(i, r#"{"a":1}"#),
            _ => panic!("allow with input"),
        }
        match decision(&serde_json::json!({"deny": true, "reason": "no"})) {
            D::Deny(r) => assert_eq!(r, "no"),
            _ => panic!("deny"),
        }
        match decision(&serde_json::json!({"deny": true})) {
            D::Deny(r) => assert_eq!(r, ""),
            _ => panic!("deny without reason"),
        }
        assert!(matches!(
            decision(&serde_json::json!({"none": true})),
            D::None
        ));
    }

    #[test]
    fn ac4_ended_cause_names_every_outcome_but_closed() {
        use streams::Outcome as O;
        let c = |o: O| ended_cause(&o);
        assert_eq!(c(O::Closed), None);
        assert_eq!(c(O::NoBinary).as_deref(), Some("no-binary"));
        assert_eq!(
            c(O::Mismatch("tools".into())).as_deref(),
            Some("mismatch(tools)")
        );
        let v = streams::VersionNeed {
            found: "2.1.200".into(),
            need: "2.1.295".into(),
        };
        assert_eq!(
            c(O::Version(v)).as_deref(),
            Some("version 2.1.200 < 2.1.295")
        );
        assert_eq!(c(O::Failed("boom".into())).as_deref(), Some("failed: boom"));
        assert_eq!(
            c(O::ConsentRefused("shell".into())).as_deref(),
            Some("consent-refused(shell)")
        );
        for (o, n) in [
            (O::Cancelled, "cancelled"),
            (O::Lagging, "lagging"),
            (O::Replaced, "replaced"),
            (O::ConsumerFailed, "consumer-failed"),
            (O::IdleTimeout, "idle-timeout"),
            (O::Gone, "gone"),
            (O::NoApp, "no-app"),
            (O::NoAccount, "no-account"),
        ] {
            assert_eq!(c(o).as_deref(), Some(n));
        }
    }
}

pub fn stored_skill(s: agent_kernel::skill_offers::StoredSkill) -> sm::StoredSkill {
    sm::StoredSkill {
        name: s.name,
        offer: s.offer,
        digest: s.digest,
        rev: s.rev,
        bytes: s.bytes,
        stale: s.stale,
        gone: s.gone,
    }
}
pub fn skill_offer_info(s: agent_kernel::skill_offers::SkillOfferInfo) -> sm::SkillOfferInfo {
    sm::SkillOfferInfo {
        name: s.name,
        description: s.description,
        digest: s.digest,
        bytes: s.bytes,
        adopted_as: s.adopted_as,
    }
}
pub fn offered_skill(s: agent_kernel::skill_offers::OfferedSkill) -> so::OfferedSkill {
    so::OfferedSkill {
        name: s.name,
        description: s.description,
        files: s
            .files
            .into_iter()
            .map(|f| so::SkillFile {
                path: f.path,
                content: f.content,
            })
            .collect(),
    }
}
