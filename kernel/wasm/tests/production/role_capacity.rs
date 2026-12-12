//! F1.3: a role call refused by a full provider pool must settle its key.

use redb::{Database, TableDefinition};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use watane_host::{Caller, Host, Limits, LocalName, Mode};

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
        // Opening the host below advances the preview generation from 1 to 2.
        state
            .insert("slots", br#"{"boot":2,"provider":999}"#.as_slice())
            .unwrap();
    }
    txn.commit().unwrap();
}

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let agent = args.next().expect("agent directory");
    let provider = args.next().expect("Claude provider directory");
    let owner = args.next().expect("echo owner directory");
    let home = tempfile::tempdir().unwrap();
    let host = Host::open(home.path(), Mode::Preview, Limits::default()).unwrap();
    host.install_folders(&[agent.into(), provider.into(), owner.into()], 0)
        .unwrap();
    drop(host);
    seed(home.path());
    let host = Host::open(home.path(), Mode::Preview, Limits::default()).unwrap();
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let role = || {
            host.call(
                &Caller::Mod(LocalName::parse("echo").unwrap()),
                &LocalName::parse("agent").unwrap(),
                "sessions.role-turn",
                json!({"key":"capacity","profile":"fixture","text":"hello"}),
            )
        };
        let first = role();
        let second = role();
        let _ = send.send((first, second));
    });
    let (first, second) = receive
        .recv_timeout(Duration::from_secs(5))
        .expect("a full pool must refuse promptly");
    let answer: Value = first.expect("first role result");
    let repeat: Value = second.expect("repeated role result");
    assert!(answer["err"]["unavailable"].is_string(), "{answer}");
    assert_eq!(
        repeat, answer,
        "the refused key replays the same typed result"
    );
    println!("F1.3 role capacity settles promptly: {answer}");
}
