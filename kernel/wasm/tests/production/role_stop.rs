//! F1.1: Stop must end an already-started Claude provider process promptly.

use redb::{Database, TableDefinition};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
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

    // F1.2: a provider stand-in reports failure and its interrupt never
    // returns. The role caller must settle without cancelling that cleanup.
    let stalled_home = tempfile::tempdir().unwrap();
    let installer = Host::open(stalled_home.path(), Mode::Preview, Limits::default()).unwrap();
    installer
        .install_folders(&[agent.into(), never_interrupt.into(), owner.into()], 0)
        .unwrap();
    drop(installer);
    seed(stalled_home.path());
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
}
