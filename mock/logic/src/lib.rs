wit_bindgen::generate!({ world: "mock", path: "../wit", generate_all });

use exports::mods::agent::script::Guest as ScriptGuest;
use exports::mods::agent::sessions::{
    Error, Guest, Page, ProfileInfo, QueuedInput, Refusal, SessionInfo,
};
use exports::watane::host::stream_producer::Guest as ProducerGuest;
use serde::{Deserialize, Serialize};
use watane::host::{caller, state, streams};

#[derive(Default, Serialize, Deserialize)]
struct Data {
    scripts: Vec<Script>,
    sessions: Vec<Session>,
    next: u64,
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
    key: String,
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
    d.scripts
        .iter()
        .find(|s| s.profile == profile && s.subject == subject)
        .cloned()
        .ok_or_else(|| refusal("input", "no installed answer for role and subject"))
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
        if profile.is_empty()
            || profile.len() > 64
            || subject.len() > 65536
            || answer.len() > 262144
        {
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
        if let Some(s) = d.sessions.iter().find(|s| s.owner == who && s.key == key) {
            return Ok(s.id.clone());
        }
        if key.len() > 256 {
            return Err(Error::TooLarge(256));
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
            key,
            profile,
            title: String::new(),
            entries: vec![],
            turn: String::new(),
            updated: 0,
            live: None,
        };
        run(&mut s, &script);
        d.sessions.push(s);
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
        let profile = get(&d, &session)?.profile.clone();
        let s = get(&d, &session)?;
        if let Some(e) = s.entries.iter().find(|e| {
            serde_json::from_str::<serde_json::Value>(e)
                .ok()
                .and_then(|v| v["body"]["key"].as_str().map(|k| k == key))
                .unwrap_or(false)
        }) {
            return Ok(serde_json::from_str::<serde_json::Value>(e).unwrap()["i"]
                .as_u64()
                .unwrap());
        }
        let script = answer(&d, &profile, &input)?;
        let s = get_mut(&mut d, &session)?;
        let before = s.entries.len();
        entry(
            s,
            "message",
            serde_json::json!({"role":"user","content":serde_json::from_str::<serde_json::Value>(&input).unwrap_or(serde_json::json!([])),"key":key}),
        );
        let n = s.entries.len() as u64;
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
        let d = load();
        Ok(d.sessions
            .iter()
            .filter(|s| {
                s.owner == owner() && after.as_ref().is_none_or(|a| s.id.as_str() > a.as_str())
            })
            .take(max.min(64) as usize)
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
            key: "k".into(),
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
        assert_eq!(
            d.sessions
                .iter()
                .find(|s| s.owner == "local/rating" && s.key == "k")
                .unwrap()
                .id,
            "mock-1"
        );
    }
}
