wit_bindgen::generate!({ world: "mock", path: "../wit", generate_all });

use exports::mods::agent::script::Guest as ScriptGuest;
use exports::mods::agent::sessions::{
    Error, Guest, Page, ProfileInfo, QueuedInput, Refusal, SessionInfo,
};
use exports::watane::host::stream_producer::Guest as ProducerGuest;
#[cfg(test)]
use fake::{caller, state, streams};
use serde::{Deserialize, Serialize};
#[cfg(not(test))]
use watane::host::{caller, state, streams};

#[derive(Default, Serialize, Deserialize)]
struct Data {
    scripts: Vec<Script>,
    sessions: Vec<Session>,
    #[serde(default)]
    keys: Vec<Kept>,
    next: u64,
}
#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    owner: String,
    key: String,
    call: String,
    session: Option<String>,
    value: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Script {
    profile: String,
    subject: String,
    answer: String,
    failed: bool,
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
    #[serde(default)]
    live: Option<String>,
}

fn load() -> Data {
    state::get("mock")
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn save(d: &Data) {
    state::put("mock", &serde_json::to_vec(d).unwrap());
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
    caller::identity()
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
fn push(id: &str, value: serde_json::Value) -> Result<(), Error> {
    streams::push(id, value.to_string().as_bytes()).map_err(|e| Error::Backend(format!("{e:?}")))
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
#[cfg(target_arch = "wasm32")]
export!(Mock);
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
        if serde_json::from_str::<serde_json::Value>(&subject).is_err() {
            return Err("subject must be JSON".into());
        }
        if !matches!(
            serde_json::from_str::<serde_json::Value>(&answer),
            Ok(serde_json::Value::Array(_))
        ) {
            return Err("answer must be ACP content blocks".into());
        }
        let mut d = load();
        d.scripts
            .retain(|s| s.profile != profile || s.subject != subject);
        d.scripts.push(Script {
            profile,
            subject,
            answer,
            failed,
        });
        save(&d);
        Ok(())
    }
    fn clear() -> Result<(), String> {
        if owner() != "page" {
            return Err("only the mock page clears scripts".into());
        }
        for s in load().sessions {
            if let Some(id) = s.live {
                streams::close(&id, &streams::Outcome::Closed);
            }
        }
        save(&Data::default());
        Ok(())
    }
}
impl Guest for Mock {
    fn profiles() -> Vec<ProfileInfo> {
        let d = load();
        let mut names: Vec<_> = d.scripts.iter().map(|s| s.profile.clone()).collect();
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
    fn check(profile: String, _overlay: String) -> Vec<Refusal> {
        if load().scripts.iter().any(|s| s.profile == profile) {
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
    fn start(
        key: String,
        profile: String,
        overlay: String,
        input: String,
    ) -> Result<String, Error> {
        let mut d = load();
        let who = owner();
        if key.len() > 256 {
            return Err(Error::TooLarge(256));
        }
        if let Some(k) = kept(&d, &who, &key) {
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
        let script = answer(&d, &profile, &input)?;
        d.next += 1;
        let id = format!("mock-{}", d.next);
        let mut s = Session {
            id: id.clone(),
            owner: who,
            profile,
            title: String::new(),
            entries: vec![],
            turn: String::new(),
            updated: 0,
            live: None,
        };
        user_turn(&mut s, &input);
        run(&mut s, &script);
        d.sessions.push(s);
        d.keys.push(Kept {
            owner: owner(),
            key,
            call: "start".into(),
            session: None,
            value: id.clone(),
        });
        save(&d);
        Ok(id)
    }
    fn start_in_folder(
        _key: String,
        _profile: String,
        _overlay: String,
        _input: String,
        _folder: String,
    ) -> Result<String, Error> {
        Err(refusal("folder", "mock has no workspace"))
    }
    fn attach(session: String, after: u64, _caps: String) -> Result<String, Error> {
        let mut d = load();
        let s = get_mut(&mut d, &session)?;
        if s.entries.len() as u64 > after.saturating_add(256) {
            return Err(Error::Behind(s.entries.len() as u64));
        }
        let id = streams::open().map_err(|e| Error::Backend(format!("{e:?}")))?;
        if let Some(old) = s.live.replace(id.clone()) {
            streams::close(&old, &streams::Outcome::Replaced);
        }
        for e in page(s, after, None, 256)?.entries {
            let entry: serde_json::Value = serde_json::from_str(&e).unwrap();
            push(
                &id,
                serde_json::json!({"_meta":{"watane":{"type":"entry","entry":entry}}}),
            )?;
        }
        push(
            &id,
            serde_json::json!({"_meta":{"watane":{"type":"synced","through":s.entries.len()}}}),
        )?;
        push(
            &id,
            serde_json::json!({"_meta":{"watane":{"type":"turn","state":serde_json::from_str::<serde_json::Value>(&s.turn).unwrap()}}}),
        )?;
        save(&d);
        Ok(id)
    }
    fn read(session: String, after: u64, before: Option<u64>, max: u32) -> Result<Page, Error> {
        let d = load();
        page(get(&d, &session)?, after, before, max)
    }
    fn say(session: String, key: String, input: String) -> Result<u64, Error> {
        let mut d = load();
        let who = owner();
        if key.len() > 256 {
            return Err(Error::TooLarge(256));
        }
        if let Some(k) = kept(&d, &who, &key) {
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
            return k.value.parse().map_err(|_| key_used());
        }
        if input.len() > 262144 {
            return Err(Error::TooLarge(262144));
        }
        let profile = get(&d, &session)?.profile.clone();
        let script = answer(&d, &profile, &input)?;
        let s = get_mut(&mut d, &session)?;
        let before = s.entries.len();
        user_turn(s, &input);
        let n = before as u64 + 1;
        run(s, &script);
        if let Some(id) = &s.live {
            for e in &s.entries[before..] {
                let entry: serde_json::Value = serde_json::from_str(e).unwrap();
                push(
                    id,
                    serde_json::json!({"_meta":{"watane":{"type":"entry","entry":entry}}}),
                )?;
            }
            push(
                id,
                serde_json::json!({"_meta":{"watane":{"type":"turn","state":serde_json::from_str::<serde_json::Value>(&s.turn).unwrap()}}}),
            )?;
        }
        d.keys.push(Kept {
            owner: who,
            key,
            call: "say".into(),
            session: Some(session),
            value: n.to_string(),
        });
        save(&d);
        Ok(n)
    }
    fn answer(
        _session: String,
        _key: String,
        _ask: String,
        _decision: String,
    ) -> Result<(), Error> {
        Err(refusal("ask", "mock has no asks"))
    }
    fn interrupt(session: String, _replacement: Option<String>) -> Result<(), Error> {
        let d = load();
        get(&d, &session)?;
        Ok(())
    }
    fn cancel(session: String) {
        let d = load();
        let _ = get(&d, &session);
    }
    fn list(after: Option<String>, max: u32) -> Result<Vec<SessionInfo>, Error> {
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
    fn rename(session: String, title: String) -> Result<(), Error> {
        let mut d = load();
        get_mut(&mut d, &session)?.title = title;
        save(&d);
        Ok(())
    }
    fn delete(session: String) -> Result<(), Error> {
        let mut d = load();
        get(&d, &session)?;
        if let Some(id) = d
            .sessions
            .iter()
            .find(|s| s.id == session)
            .and_then(|s| s.live.as_ref())
        {
            streams::close(id, &streams::Outcome::Closed);
        }
        d.sessions.retain(|s| s.id != session);
        save(&d);
        Ok(())
    }
    fn queued(session: String) -> Result<Vec<QueuedInput>, Error> {
        let d = load();
        get(&d, &session)?;
        Ok(vec![])
    }
    fn unqueue(session: String, _n: u64) -> Result<(), Error> {
        let d = load();
        get(&d, &session)?;
        Err(Error::UnknownInput)
    }
    fn take_back(session: String, _allow: String) -> Result<(), Error> {
        let d = load();
        get(&d, &session)?;
        Err(Error::UnknownAllow)
    }
}
impl ProducerGuest for Mock {
    fn ready(_s: String) {}
    fn ended(stream: String, _outcome: streams::Outcome) {
        let mut d = load();
        for s in &mut d.sessions {
            if s.live.as_deref() == Some(&stream) {
                s.live = None;
            }
        }
        save(&d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn session() -> Session {
        Session {
            id: "mock-1".into(),
            owner: "local/rating".into(),
            profile: "rater".into(),
            title: String::new(),
            entries: vec![],
            turn: String::new(),
            updated: 0,
            live: None,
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
        static NEXT: RefCell<u64> = const { RefCell::new(0) };
    }
    pub fn reset() {
        WHO.with(|x| *x.borrow_mut() = "page".into());
        KV.with(|x| x.borrow_mut().clear());
        NEXT.with(|x| *x.borrow_mut() = 0);
    }
    pub fn who(value: &str) {
        WHO.with(|x| *x.borrow_mut() = value.into());
    }
    pub mod caller {
        pub fn identity() -> String {
            super::WHO.with(|x| x.borrow().clone())
        }
    }
    pub mod state {
        pub fn get(key: &str) -> Option<Vec<u8>> {
            super::KV.with(|x| x.borrow().get(key).cloned())
        }
        pub fn put(key: &str, value: &[u8]) {
            super::KV.with(|x| {
                x.borrow_mut().insert(key.into(), value.to_vec());
            });
        }
    }
    pub mod streams {
        pub use crate::watane::host::streams::{Outcome, StreamError};
        pub fn open() -> Result<String, StreamError> {
            Ok(super::NEXT.with(|x| {
                let mut n = x.borrow_mut();
                *n += 1;
                format!("s{}", *n)
            }))
        }
        pub fn push(_s: &str, _body: &[u8]) -> Result<(), StreamError> {
            Ok(())
        }
        pub fn close(_s: &str, _outcome: &Outcome) {}
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    const IN1: &str = r#"[{"type":"text","text":"item-1"}]"#;
    const IN2: &str = r#"[{"type":"text","text":"item-2"}]"#;
    fn setup() {
        fake::reset();
        <Mock as ScriptGuest>::install("rater".into(), IN1.into(), "[]".into(), false).unwrap();
        <Mock as ScriptGuest>::install("rater".into(), IN2.into(), "[]".into(), false).unwrap();
        fake::who("local/rating");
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
        let a =
            <Mock as Guest>::start("k".into(), "rater".into(), "{}".into(), IN1.into()).unwrap();
        <Mock as Guest>::delete(a.clone()).unwrap();
        let b =
            <Mock as Guest>::start("k".into(), "rater".into(), "{}".into(), IN1.into()).unwrap();
        assert_eq!(a, b);
        assert!(<Mock as Guest>::list(None, 64).unwrap().is_empty());
    }
    #[test]
    fn adv_s239_say_key_reused_on_other_session() {
        setup();
        let a =
            <Mock as Guest>::start("ka".into(), "rater".into(), "{}".into(), IN1.into()).unwrap();
        let b =
            <Mock as Guest>::start("kb".into(), "rater".into(), "{}".into(), IN1.into()).unwrap();
        <Mock as Guest>::say(a, "k2".into(), IN2.into()).unwrap();
        assert!(matches!(
            <Mock as Guest>::say(b, "k2".into(), IN2.into()),
            Err(Error::Refused(_))
        ));
    }
    #[test]
    fn adv_s239_say_reuses_start_key() {
        setup();
        let a =
            <Mock as Guest>::start("k".into(), "rater".into(), "{}".into(), IN1.into()).unwrap();
        assert!(matches!(
            <Mock as Guest>::say(a, "k".into(), IN2.into()),
            Err(Error::Refused(_))
        ));
    }
    #[test]
    fn held_s239_owner_scope_and_idempotence() {
        setup();
        let a =
            <Mock as Guest>::start("k".into(), "rater".into(), "{}".into(), IN1.into()).unwrap();
        assert_eq!(
            <Mock as Guest>::start("k".into(), "rater".into(), "{}".into(), IN1.into()).unwrap(),
            a
        );
        assert_eq!(
            <Mock as Guest>::read(a.clone(), 0, None, 64).unwrap().last,
            4
        );
        <Mock as Guest>::say(a.clone(), "more".into(), IN2.into()).unwrap();
        let n = <Mock as Guest>::read(a.clone(), 0, None, 64).unwrap().last;
        <Mock as Guest>::say(a.clone(), "more".into(), IN2.into()).unwrap();
        assert_eq!(
            <Mock as Guest>::read(a.clone(), 0, None, 64).unwrap().last,
            n
        );
        fake::who("local/ranking");
        assert!(matches!(
            <Mock as Guest>::read(a.clone(), 0, None, 64),
            Err(Error::NotOwner)
        ));
        assert!(matches!(
            <Mock as Guest>::attach(a.clone(), 0, "{}".into()),
            Err(Error::NotOwner)
        ));
        assert!(matches!(
            <Mock as Guest>::say(a.clone(), "other".into(), IN2.into()),
            Err(Error::NotOwner)
        ));
        assert!(matches!(
            <Mock as Guest>::rename(a.clone(), "title".into()),
            Err(Error::NotOwner)
        ));
        assert!(matches!(
            <Mock as Guest>::delete(a.clone()),
            Err(Error::NotOwner)
        ));
        assert!(<Mock as Guest>::list(None, 64).unwrap().is_empty());
        assert!(
            <Mock as ScriptGuest>::install("rater".into(), IN1.into(), "[]".into(), false).is_err()
        );
        assert!(<Mock as ScriptGuest>::clear().is_err());
        fake::who("local/rating");
        assert_eq!(<Mock as Guest>::read(a, 0, None, 64).unwrap().last, n);
    }
    #[test]
    fn ac_s245_owner_keys_and_replay_scope() {
        setup();
        let a = <Mock as Guest>::start("shared".into(), "rater".into(), "{}".into(), IN1.into())
            .unwrap();
        assert!(matches!(
            <Mock as Guest>::say(a.clone(), "shared".into(), IN2.into()),
            Err(Error::Refused(_))
        ));
        <Mock as Guest>::say(a.clone(), "say-key".into(), IN2.into()).unwrap();
        assert!(matches!(
            <Mock as Guest>::start("say-key".into(), "rater".into(), "{}".into(), IN1.into()),
            Err(Error::Refused(_))
        ));
        fake::who("local/ranking");
        let b = <Mock as Guest>::start("shared".into(), "rater".into(), "{}".into(), IN1.into())
            .unwrap();
        assert_ne!(a, b);
        <Mock as Guest>::say(b, "ranking-say".into(), IN2.into()).unwrap();
        assert!(matches!(
            <Mock as Guest>::say(a, "ranking-say".into(), IN2.into()),
            Err(Error::NotOwner)
        ));
    }
    #[test]
    fn ac_s245_key_and_input_limits() {
        setup();
        let long = "k".repeat(257);
        assert!(matches!(
            <Mock as Guest>::start(long.clone(), "rater".into(), "{}".into(), IN1.into()),
            Err(Error::TooLarge(256))
        ));
        let a = <Mock as Guest>::start("start".into(), "rater".into(), "{}".into(), IN1.into())
            .unwrap();
        assert!(matches!(
            <Mock as Guest>::say(a.clone(), long, IN2.into()),
            Err(Error::TooLarge(256))
        ));
        assert!(matches!(
            <Mock as Guest>::say(a, "say".into(), "x".repeat(262145)),
            Err(Error::TooLarge(262144))
        ));
    }
    #[test]
    fn ac_s245_start_begins_with_user_message_and_running_turn() {
        setup();
        let a = <Mock as Guest>::start("start".into(), "rater".into(), "{}".into(), IN1.into())
            .unwrap();
        let entries = <Mock as Guest>::read(a, 0, None, 64).unwrap().entries;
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
            <Mock as Guest>::start(format!("k{n}"), "rater".into(), "{}".into(), IN1.into())
                .unwrap();
        }
        let ids = <Mock as Guest>::list(Some("mock-2".into()), 20).unwrap();
        assert_eq!(ids.len(), 10);
        assert_eq!(ids[0].id, "mock-3");
        assert_eq!(ids[7].id, "mock-10");
        assert!(<Mock as Guest>::list(Some("missing".into()), 20)
            .unwrap()
            .is_empty());
        assert!(matches!(
            <Mock as Guest>::list(None, 0),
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
        let err = <Mock as Guest>::start("k".into(), "unknown".into(), "{}".into(), IN1.into())
            .unwrap_err();
        assert!(matches!(err, Error::Refused(ref refusals) if refusals[0].field == "profile"));
    }
    fn entries(id: &str) -> Vec<serde_json::Value> {
        <Mock as Guest>::read(id.into(), 0, None, 64)
            .unwrap()
            .entries
            .iter()
            .map(|e| serde_json::from_str(e).unwrap())
            .collect()
    }
    #[test]
    fn ac_s287_say_writes_user_message_and_running_turn_like_the_kernel() {
        setup();
        let a =
            <Mock as Guest>::start("s".into(), "rater".into(), "{}".into(), IN1.into()).unwrap();
        assert_eq!(
            <Mock as Guest>::say(a.clone(), "k".into(), IN2.into()).unwrap(),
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
        let a = <Mock as Guest>::start("s".into(), "rater".into(), "{}".into(), "\"hello\"".into())
            .unwrap();
        <Mock as Guest>::say(a.clone(), "k".into(), "\"more\"".into()).unwrap();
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
        <Mock as ScriptGuest>::install("rater".into(), "hello".into(), "[]".into(), false)
            .unwrap();
        fake::who("local/rating");
        let a = <Mock as Guest>::start("s".into(), "rater".into(), "{}".into(), "hello".into())
            .unwrap();
        <Mock as Guest>::say(a.clone(), "k".into(), "hello".into()).unwrap();
        let es = entries(&a);
        let text = serde_json::json!([{"type":"text","text":"hello"}]);
        assert_eq!(es[0]["body"]["content"], text);
        assert_eq!(es[4]["body"]["content"], text);
    }
    #[test]
    fn ac_s287_start_refuses_input_over_262144_bytes() {
        setup();
        assert!(matches!(
            <Mock as Guest>::start("s".into(), "rater".into(), "{}".into(), "x".repeat(262145)),
            Err(Error::TooLarge(262144))
        ));
    }
    #[test]
    fn adv_s239_say_key_after_delete_is_kept() {
        setup();
        let a =
            <Mock as Guest>::start("k".into(), "rater".into(), "{}".into(), IN1.into()).unwrap();
        let n = <Mock as Guest>::say(a.clone(), "more".into(), IN2.into()).unwrap();
        <Mock as Guest>::delete(a.clone()).unwrap();
        assert_eq!(
            <Mock as Guest>::say(a, "more".into(), IN2.into()).unwrap(),
            n
        );
    }
}
