//! F1.1: Stop must end an already-started Claude provider process promptly.

use redb::{Database, TableDefinition};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use watane_host::{Caller, Host, Limits, LocalName, Mode};

fn until<T>(what: &str, mut read: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(value) = read() {
            return value;
        }
        assert!(Instant::now() < end, "timed out: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn seed(home: &Path) {
    let db = Database::open(home.join("state/state.redb")).unwrap();
    let txn = db.begin_write().unwrap();
    {
        let id = blake3::hash(b"local/agent").to_hex()[..32].to_owned();
        let mut state = txn
            .open_table(TableDefinition::<&str, &[u8]>::new(
                format!("s/{id}").as_str(),
            ))
            .unwrap();
        let profile: &[u8] = br#"{"backend":"claude","tools":[]}"#;
        let hash = format!("{:x}", Sha256::digest(profile));
        let access =
            serde_json::to_vec(&json!([{"profile":"fixture","digest":hash,"rev":1}])).unwrap();
        let index = serde_json::to_vec(
            &json!([{"name":"fixture","digest":hash,"rev":1,"bytes":profile.len()}]),
        )
        .unwrap();
        state.insert("profile/fixture", profile).unwrap();
        state
            .insert("access/local/echo", access.as_slice())
            .unwrap();
        state.insert("profiles", index.as_slice()).unwrap();
    }
    txn.commit().unwrap();
}

fn reserve_other_provider_slots(home: &Path) {
    let db = Database::open(home.join("state/state.redb")).unwrap();
    let txn = db.begin_write().unwrap();
    {
        let id = blake3::hash(b"local/agent").to_hex()[..32].to_owned();
        let mut state = txn
            .open_table(TableDefinition::<&str, &[u8]>::new(
                format!("s/{id}").as_str(),
            ))
            .unwrap();
        // Seven synthetic streams leave exactly one global slot for the held turn.
        // Its Stop must release that slot before the next drive can run.
        state
            .insert("slots", br#"{"boot":2,"provider":7}"#.as_slice())
            .unwrap();
    }
    txn.commit().unwrap();
}

fn call(host: &Host, function: &str, args: Value) -> Value {
    host.call(
        &Caller::Mod(LocalName::parse("echo").unwrap()),
        &LocalName::parse("agent").unwrap(),
        function,
        args,
    )
    .unwrap()
}

fn exited(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return true;
    };
    stat.rsplit_once(") ")
        .is_some_and(|(_, rest)| rest.starts_with('Z'))
}

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let agent = args.next().expect("agent directory");
    let provider = args.next().expect("Claude provider directory");
    let owner = args.next().expect("echo owner directory");
    let fake = args.next().expect("fake-claude binary");
    let never_interrupt = args.next().expect("never-interrupt provider directory");
    let home = tempfile::tempdir().unwrap();
    let host = Host::open(home.path(), Mode::Preview, Limits::default()).unwrap();
    host.install_folders(
        &[agent.clone().into(), provider.into(), owner.clone().into()],
        0,
    )
    .unwrap();
    drop(host);
    seed(home.path());
    let fixture = home.path().join("fake");
    fs::create_dir(&fixture).unwrap();
    fs::copy(fake, fixture.join("fake-claude-real")).unwrap();
    fs::write(
        fixture.join("fake-claude.json"),
        json!({"steps":[
            {"do":"expect-user","contains":"hello"},
            {"do":"sleep","ms":15000},
            {"do":"message","text":"too late"},
            {"do":"result"}, {"do":"idle"}
        ]})
        .to_string(),
    )
    .unwrap();
    let wrapper = fixture.join("fake-claude");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nif [ \"${{1:-}}\" != '--version' ]; then printf '%s' \"$$\" > '{pid}'; fi\nexec '{real}' \"$@\"\n",
            pid = fixture.join("pid").display(),
            real = fixture.join("fake-claude-real").display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let host = Arc::new(Host::open(home.path(), Mode::Preview, Limits::default()).unwrap());
    host.set_fake_claude(&wrapper).unwrap();
    let driven_host = host.clone();
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let result = call(
            &driven_host,
            "sessions.role-turn",
            json!({"key":"stop","profile":"fixture","text":"hello"}),
        );
        let _ = send.send(result);
    });
    let pid: u32 = until("fake Claude started", || {
        fs::read_to_string(fixture.join("pid"))
            .ok()
            .and_then(|s| s.parse().ok())
    });
    until("fake Claude received input", || {
        fs::read_to_string(fixture.join("fake-claude.log"))
            .ok()
            .filter(|s| s.contains("hello"))
    });
    assert!(
        !exited(pid),
        "fake Claude pid {pid} was not alive before Stop"
    );
    let session = until("role session", || {
        let list = call(&host, "sessions.list", json!({"after":null,"max":10}));
        list["ok"][0]["id"].as_str().map(str::to_owned)
    });
    assert_eq!(
        call(&host, "sessions.cancel", json!({"session":session})),
        Value::Null
    );
    let stopped = receive
        .recv_timeout(Duration::from_secs(3))
        .expect("a silent provider must not hold the stopped role call");
    assert!(stopped.get("err").is_some(), "{stopped}");
    let deadline = Instant::now() + Duration::from_secs(3);
    while !exited(pid) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        exited(pid),
        "Stop left fake Claude pid {pid} running beyond 3 s"
    );
    println!("F1.1 Stop ended fake Claude pid {pid} promptly");

    // F1.7: an errored provider process sends a terminal cause before EOF.
    // The kernel must store that bare code and refuse the role answer.
    fs::write(
        fixture.join("fake-claude.json"),
        json!({"steps":[
            {"do":"expect-user","contains":"second"}, {"do":"exit","code":2}
        ]})
        .to_string(),
    )
    .unwrap();
    let failed = call(
        &host,
        "sessions.role-turn",
        json!({"key":"failed-end","profile":"fixture","text":"second"}),
    );
    assert!(failed["err"]["failed"].is_string(), "{failed}");
    let list = call(&host, "sessions.list", json!({"after":null,"max":10}));
    let ended = list["ok"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] != session)
        .expect("new failed session")["id"]
        .as_str()
        .unwrap();
    let page = call(
        &host,
        "sessions.read",
        json!({"session":ended,"after":0,"before":null,"max":256}),
    );
    let entries = page["ok"]["entries"].as_array().unwrap();
    let stop = entries
        .iter()
        .filter_map(|line| serde_json::from_str::<Value>(line.as_str()?).ok())
        .find(|entry| entry["kind"] == "turn" && entry["body"]["stop"]["kind"] == "failed")
        .expect("terminal turn");
    assert_eq!(stop["body"]["stop"]["error"], "provider-ended", "{stop}");
    assert_eq!(stop["body"]["stop"]["cause"], "failed", "{stop}");
    println!("F1.7 provider failure cause survived the wrapper");

    // F0.ci5: the 0.2 drive opens a new provider resource for a later turn. Stop must
    // interrupt that resumed resource, not just commit idle in the kernel record.
    let uuid = "5b1f0a52-3c1e-4c53-9d0e-7a1d3f6c2b12";
    fs::write(
        fixture.join("fake-claude.json"),
        json!({"init":{"session_id":uuid},"steps":[
            {"do":"expect-user","contains":"resume setup"},
            {"do":"message","text":"setup done"}, {"do":"result"}, {"do":"idle"}
        ]})
        .to_string(),
    )
    .unwrap();
    let session = call(
        &host,
        "sessions.start",
        json!({"key":"resume-stop","profile":"fixture","overlay":"{}","input":"resume setup"}),
    )["ok"]
        .as_str()
        .expect("new Claude session")
        .to_owned();
    let driven_host = host.clone();
    let first_session = session.clone();
    let first = thread::spawn(move || {
        call(
            &driven_host,
            "sessions.drive",
            json!({"session":first_session}),
        )
    });
    assert!(
        first.join().unwrap().get("err").is_none(),
        "setup drive failed"
    );
    fs::write(
        fixture.join("fake-claude.json"),
        json!({"init":{"session_id":uuid},"steps":[
            {"do":"expect-user","contains":"stop resumed turn"},
            {"do":"long-turn","entries":1200,"every-ms":100}
        ]})
        .to_string(),
    )
    .unwrap();
    let mark = fs::metadata(fixture.join("fake-claude.log")).unwrap().len() as usize;
    assert!(call(
        &host,
        "sessions.say",
        json!({"session":session,"key":"resume-stop-2","input":"stop resumed turn"}),
    )
    .get("err")
    .is_none());
    let driven_host = host.clone();
    let second_session = session.clone();
    let second = thread::spawn(move || {
        call(
            &driven_host,
            "sessions.drive",
            json!({"session":second_session}),
        )
    });
    let entries = || {
        call(
            &host,
            "sessions.read",
            json!({"session":session,"after":0,"before":null,"max":256}),
        )["ok"]["entries"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|line| serde_json::from_str::<Value>(line.as_str()?).ok())
            .collect::<Vec<_>>()
    };
    until("resumed fake's first entry", || {
        entries()
            .iter()
            .any(|e| {
                e["kind"] == "message"
                    && e["body"]["content"][0]["text"]
                        .as_str()
                        .is_some_and(|t| t.starts_with("entry 1 "))
            })
            .then_some(())
    });
    assert!(
        call(
            &host,
            "sessions.interrupt",
            json!({"session":session,"replacement":null})
        )
        .get("err")
        .is_none(),
        "Stop was refused"
    );
    let delivery_deadline = Instant::now() + Duration::from_millis(500);
    until("resumed turn interrupted", || {
        entries()
            .iter()
            .rev()
            .find(|e| e["kind"] == "turn")
            .filter(|e| e["body"]["stop"]["kind"] == "interrupted")
            .map(|_| ())
    });
    let fake_lines = || {
        fs::read_to_string(fixture.join("fake-claude.log"))
            .unwrap_or_default()
            .get(mark..)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect::<Vec<_>>()
    };
    while !fake_lines().iter().any(|row| {
        row["stdin"]
            .as_str()
            .and_then(|line| serde_json::from_str::<Value>(line).ok())
            .is_some_and(|line| line["request"]["subtype"] == "interrupt")
    }) {
        assert!(
            Instant::now() < delivery_deadline,
            "Stop returned before Claude received interrupt"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let driven = second.join().expect("resumed drive thread");
    assert!(
        driven.get("err").is_some(),
        "interrupted drive should settle: {driven}"
    );
    thread::sleep(Duration::from_millis(300)); // catch late duplicate cleanup writes
    let log = fake_lines();
    assert!(
        log.iter().any(|row| row["args"]
            .as_array()
            .is_some_and(|args| args.iter().any(|arg| arg == &format!("--resume={uuid}")))),
        "second launch did not resume {uuid}"
    );
    let interrupts = log
        .iter()
        .filter(|row| {
            row["stdin"]
                .as_str()
                .and_then(|line| serde_json::from_str::<Value>(line).ok())
                .is_some_and(|line| line["request"]["subtype"] == "interrupt")
        })
        .count();
    assert_eq!(
        interrupts, 1,
        "Stop must interrupt the resumed provider exactly once: {log:?}"
    );
    println!("F0.ci5 Stop reached the resumed provider exactly once");

    // F1.2: a provider stand-in reports failure and its interrupt never
    // returns. The role caller must settle without cancelling that cleanup.
    let stalled_home = tempfile::tempdir().unwrap();
    let installer = Host::open(stalled_home.path(), Mode::Preview, Limits::default()).unwrap();
    installer
        .install_folders(&[agent.into(), never_interrupt.into(), owner.into()], 0)
        .unwrap();
    drop(installer);
    seed(stalled_home.path());
    reserve_other_provider_slots(stalled_home.path());
    let stalled_host =
        Arc::new(Host::open(stalled_home.path(), Mode::Preview, Limits::default()).unwrap());
    let driven_host = stalled_host.clone();
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let result = call(
            &driven_host,
            "sessions.role-turn",
            json!({"key":"never-ack","profile":"fixture","text":"never-ack"}),
        );
        let _ = send.send(result);
    });
    let started = Instant::now();
    let failed = receive
        .recv_timeout(Duration::from_secs(2))
        .expect("an unacknowledged interrupt must not hold the failed caller");
    assert!(failed["err"]["failed"].is_string(), "{failed}");
    assert!(started.elapsed() < Duration::from_secs(2));
    until("pending provider interrupt survives the caller", || {
        let probe = stalled_host
            .call(
                &Caller::Mod(LocalName::parse("agent").unwrap()),
                &LocalName::parse("claude-code").unwrap(),
                "sessions.compact",
                json!({"session":"stalled"}),
            )
            .ok()?;
        probe.get("ok").map(|_| ())
    });
    println!("F1.2 failed role settled without interrupt acknowledgement");

    // F1.3: an active owner's Stop must settle even if the provider never
    // acknowledges interrupt. The turn and provider slot must be released.
    let session = call(
        &stalled_host,
        "sessions.start",
        json!({
            "key":"hold-stop", "profile":"fixture", "overlay":"{}", "input":"hold-interrupt"
        }),
    )["ok"]
        .as_str()
        .expect("held session")
        .to_owned();
    let driven_host = stalled_host.clone();
    let held_session = session.clone();
    thread::spawn(move || {
        let _ = call(
            &driven_host,
            "sessions.drive",
            json!({"session":held_session}),
        );
    });
    until("held provider events", || {
        stalled_host
            .call(
                &Caller::Mod(LocalName::parse("agent").unwrap()),
                &LocalName::parse("claude-code").unwrap(),
                "sessions.compact",
                json!({"session":"hold-ready"}),
            )
            .ok()
            .and_then(|v| v.get("ok").map(|_| ()))
    });
    let stop_host = stalled_host.clone();
    let stop_session = session.clone();
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let result = call(
            &stop_host,
            "sessions.interrupt",
            json!({"session":stop_session,"replacement":null}),
        );
        let _ = send.send(result);
    });
    let stopped = receive
        .recv_timeout(Duration::from_secs(2))
        .expect("AGT-F-60: Stop must not wait on an unacknowledged provider interrupt");
    assert!(stopped.get("err").is_none(), "{stopped}");
    let delivery_start = Instant::now();
    let page = call(
        &stalled_host,
        "sessions.read",
        json!({"session":session,"after":0,"before":null,"max":256}),
    );
    assert!(
        page["ok"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|line| serde_json::from_str::<Value>(line.as_str()?).ok())
            .any(|entry| entry["kind"] == "turn" && entry["body"]["stop"]["kind"] == "interrupted"),
        "AGT-F-36: Stop did not commit idle interrupted: {page}"
    );
    assert!(
        delivery_start.elapsed() < Duration::from_secs(2),
        "Stop's terminal entry must be readable promptly after Stop returns"
    );
    until("Stop's distinct interrupt remains detached", || {
        stalled_host
            .call(
                &Caller::Mod(LocalName::parse("agent").unwrap()),
                &LocalName::parse("claude-code").unwrap(),
                "sessions.compact",
                json!({"session":"stop-interrupt-pending"}),
            )
            .ok()?
            .get("ok")
            .map(|_| ())
    });
    thread::sleep(Duration::from_millis(300));
    let still_pending = stalled_host.call(
        &Caller::Mod(LocalName::parse("agent").unwrap()),
        &LocalName::parse("claude-code").unwrap(),
        "sessions.compact",
        json!({"session":"stop-interrupt-pending"}),
    );
    assert!(
        still_pending.as_ref().ok().and_then(|value| value.get("ok")).is_some(),
        "S480 R2.1: Stop's detached interrupt was dropped within 300 ms: {still_pending:?}"
    );
    let next = call(
        &stalled_host,
        "sessions.start",
        json!({"key":"after-hold-stop","profile":"fixture","overlay":"{}","input":"hold-interrupt again"}),
    );
    let next_session = next["ok"]
        .as_str()
        .expect("Stop released the session slot")
        .to_owned();
    let driven_host = stalled_host.clone();
    let next_for_drive = next_session.clone();
    thread::spawn(move || {
        let _ = call(
            &driven_host,
            "sessions.drive",
            json!({"session":next_for_drive}),
        );
    });
    until("provider slot available after Stop", || {
        let page = call(
            &stalled_host,
            "sessions.read",
            json!({"session":next_session,"after":0,"before":null,"max":256}),
        );
        page["ok"]["entries"]
            .as_array()?
            .iter()
            .filter_map(|line| serde_json::from_str::<Value>(line.as_str()?).ok())
            .find(|entry| entry["kind"] == "turn" && entry["body"]["state"] == "running")
            .map(|_| ())
    });
    println!("F1.3 Stop settled without provider interrupt acknowledgement");
}
