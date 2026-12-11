//! The watane 19.3/19.7 consumer seam. Drive the real adapter with direct events and outcomes.
use agent_kernel::{
    AnswerIntent, Called, DriveOutcome, FakeHost, HostCall, Kernel, KernelError, MemState,
    ProviderEvent, Record, SinkOutcome, State, Stop, Turn,
};
use serde_json::json;
use std::{cell::RefCell, collections::BTreeMap};

const FOLDER: &str = "/home/alice/notes";
const WHAT: &str = "workspace:/home/alice/notes";

thread_local! { static ADAPTERS: RefCell<BTreeMap<String, Vec<u8>>> = const { RefCell::new(BTreeMap::new()) }; }

fn begin(k: &mut Kernel<MemState, FakeHost>, id: &str) -> String {
    let intent = k.drive_begin("page", id).unwrap();
    assert_eq!(intent.session, id);
    id.into()
}

fn item(
    k: &mut Kernel<MemState, FakeHost>,
    id: &str,
    event: ProviderEvent,
) -> Result<Called<Vec<AnswerIntent>>, KernelError> {
    let turn = Record::load(&mut k.state, id).unwrap().drive_turn;
    k.drive_claude_event("page", id, turn, event)
}

fn feed(
    k: &mut Kernel<MemState, FakeHost>,
    id: &str,
    lines: Vec<(u64, Vec<u8>)>,
) -> Result<Called<SinkOutcome>, KernelError> {
    use agent_kernel::adapters::claude::{facts, ClaudeAdapter, Fact};
    let saved = ADAPTERS.with(|a| a.borrow().get(id).cloned());
    let mut adapter = ClaudeAdapter::from_state(saved.as_deref(), true);
    let mut pushes = Vec::new();
    for (_, raw) in lines {
        for fact in facts(&raw) {
            let event = match fact {
                Fact::Workspace(v) => ProviderEvent::Workspace(v),
                Fact::ConsentPending(v) => ProviderEvent::Consent(Some(v)),
                Fact::Session(v) => ProviderEvent::ClaudeSession(v),
                Fact::Folder(v) => ProviderEvent::Folder(v),
            };
            pushes.extend(item(k, id, event)?.pushes);
        }
        let kind = serde_json::from_slice::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v["type"].as_str().map(str::to_string));
        if kind.as_deref() == Some("initialized") {
            pushes.extend(item(k, id, ProviderEvent::Consent(None))?.pushes);
        }
        if kind.as_deref() == Some("consent-pending") {
            continue; // launch progress is a host event, never a Claude stdout line
        }
        for out in adapter.line(&raw, k.host.now) {
            pushes.extend(item(k, id, ProviderEvent::Out(out))?.pushes);
        }
    }
    ADAPTERS.with(|a| {
        a.borrow_mut().insert(id.into(), adapter.to_state());
    });
    Ok(Called {
        value: SinkOutcome::Taken,
        pushes,
    })
}

fn ended(
    k: &mut Kernel<MemState, FakeHost>,
    id: &str,
    cause: Option<String>,
) -> Result<(), KernelError> {
    let turn = Record::load(&mut k.state, id).unwrap().drive_turn;
    k.drive_end(
        "page",
        id,
        turn,
        DriveOutcome::Failed(cause.unwrap_or_else(|| "provider-ended".into())),
    )
}

#[test]
fn ac1_ac2_ac3_workspace_stream_lifecycle() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let rec = Record::load(&mut k.state, &id).unwrap();
    assert!(rec.folder.is_none());
    let intent = k.drive_begin("page", &id).unwrap();
    let stream = id.clone();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(intent.launch.as_deref().unwrap()).unwrap()
            ["workspace"],
        FOLDER
    );

    let pending = json!({"type": "consent-pending", "what": WHAT});
    let call = feed(&mut k, &stream, vec![(1, pending.to_string().into_bytes())]).unwrap();
    assert_eq!(call.value, SinkOutcome::Taken);
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Running { activity: None, .. }
    ));
    let attached = k.attach_snapshot("page", &id, 0).unwrap();
    assert_eq!(attached.turn.to_json()["activity"]["what"], WHAT);

    let initialized = json!({"type": "initialized", "workspace": FOLDER});
    let call = feed(
        &mut k,
        &stream,
        vec![(2, initialized.to_string().into_bytes())],
    )
    .unwrap();
    assert!(call
        .pushes
        .iter()
        .any(|p| p.value["state"]["state"] == "running"
            && p.value["state"].get("activity").is_none()));
    assert_eq!(
        k.list("page", None, 5).unwrap()[0].workspace.as_deref(),
        Some(FOLDER)
    );

    let response = json!({
        "type": "assistant", "uuid": "answer-1", "session_id": "provider-1",
        "message": {"id": "message-1", "type": "message", "role": "assistant",
            "model": "fake", "content": [{"type": "text", "text": "I read the notes."}]}
    });
    feed(
        &mut k,
        &stream,
        vec![(3, response.to_string().into_bytes())],
    )
    .unwrap();
    ended(&mut k, &stream, Some("gone".into())).unwrap();
    let rec = Record::load(&mut k.state, &id).unwrap();
    assert!(rec.streams.iter().all(|s| s != &stream));
    assert!(
        matches!(rec.turn, Turn::Idle { stop: Stop::Failed { error, .. }, .. } if error == "gone")
    );
    let entries = k.read("page", &id, 0, None, 20).unwrap().entries;
    assert!(entries.iter().any(|e| e.contains("hello")));
    assert!(entries.iter().any(|e| e.contains("I read the notes.")));
    let entries: Vec<serde_json::Value> = entries
        .iter()
        .map(|e| serde_json::from_str(e).unwrap())
        .collect();
    let said = |e: &&serde_json::Value| e.to_string().contains("I read the notes.");
    let agent: Vec<_> = entries.iter().filter(said).collect();
    assert_eq!(agent.len(), 1, "{entries:?}");
    assert_eq!(agent[0]["kind"], "message");
    assert_eq!(agent[0]["body"]["role"], "agent");
    assert_eq!(agent[0]["body"]["content"][0]["text"], "I read the notes.");
    assert!(
        entries.iter().all(|e| e["kind"] != "unknown"),
        "{entries:?}"
    );

    let next = k
        .start_in_folder("page", "next", "scratch", "{}", "again", FOLDER)
        .unwrap()
        .value;
    let stream = begin(&mut k, &next);
    assert!(k.attach_snapshot("page", &next, 0).is_ok());
    let call = feed(&mut k, &stream, vec![(1, pending.to_string().into_bytes())]).unwrap();
    assert!(call
        .pushes
        .iter()
        .any(|p| p.value["state"]["activity"]["what"] == WHAT));
    let refused = format!("consent-refused({WHAT})");
    ended(&mut k, &stream, Some(refused.clone())).unwrap();
    let rec = Record::load(&mut k.state, &next).unwrap();
    assert!(rec.streams.is_empty());
    assert!(rec.folder.is_none());
    assert!(
        matches!(rec.turn, Turn::Idle { stop: Stop::Failed { error, .. }, .. } if error == refused)
    );
}

#[test]
fn ac1_host_rejects_a_forbidden_drive_launch() {
    let cause = "bad-launch: workspace: protected folder";
    let host = FakeHost {
        start_error: Some(cause.into()),
        ..FakeHost::default()
    };
    let mut k = Kernel::new(MemState::default(), host);
    let id = k
        .start_in_folder(
            "page",
            "first",
            "scratch",
            "{}",
            "hello",
            "/home/alice/.ssh",
        )
        .unwrap()
        .value;
    let intent = k.drive_begin("page", &id).unwrap();
    let launch = intent.launch.unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&launch).unwrap()["workspace"],
        "/home/alice/.ssh"
    );
    let error = agent_kernel::Host::start_provider(&mut k.host, &launch, "hello").unwrap_err();
    assert_eq!(error, cause);
    k.drive_end("page", &id, intent.turn, DriveOutcome::Failed(error))
        .unwrap();
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Idle {
            stop: Stop::Failed { .. },
            ..
        }
    ));
}

#[test]
fn ac2_wrapped_stdout_cannot_start_a_consent_wait() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let stream = begin(&mut k, &id);
    let stdout = json!({"type": "consent-pending", "what": WHAT});
    let wrapped = json!({"type": "wrapped", "line": stdout.to_string()});
    feed(&mut k, &stream, vec![(1, wrapped.to_string().into_bytes())]).unwrap();
    let snapshot = k.attach_snapshot("page", &id, 0).unwrap();
    assert!(snapshot.turn.to_json().get("activity").is_none());
}

#[test]
fn ac4_picked_folder_never_offers_recursive_write_keys() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let stream = begin(&mut k, &id);
    assert!(k.attach_snapshot("page", &id, 0).is_ok());
    let path = format!("{FOLDER}/entry.txt");
    let lines = [
        json!({"type": "initialized", "workspace": FOLDER}),
        json!({"type": "system", "subtype": "init", "cwd": FOLDER}),
        json!({"type": "ask", "id": "write", "tool": "Write", "path": path,
            "input": {"file_path": path, "content": "notes"}, "tool_use_id": "tu1", "expires-at": 9000}),
    ];
    feed(
        &mut k,
        &stream,
        lines
            .into_iter()
            .enumerate()
            .map(|(i, v)| (i as u64 + 1, v.to_string().into_bytes()))
            .collect(),
    )
    .unwrap();
    let page = k.read("page", &id, 0, None, 20).unwrap();
    let ask = page
        .entries
        .iter()
        .map(|e| serde_json::from_str::<serde_json::Value>(e).unwrap())
        .find(|e| e["kind"] == "ask")
        .unwrap();
    assert!(ask["body"].get("reach").is_none());
}

#[test]
fn ac2_attach_after_initialized_shows_no_consent() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let stream = begin(&mut k, &id);
    let pending = json!({"type": "consent-pending", "what": WHAT});
    let initialized = json!({"type": "initialized", "workspace": FOLDER});
    feed(
        &mut k,
        &stream,
        vec![
            (1, pending.to_string().into_bytes()),
            (2, initialized.to_string().into_bytes()),
        ],
    )
    .unwrap();
    let snapshot = k.attach_snapshot("page", &id, 0).unwrap();
    assert!(snapshot.turn.to_json().get("activity").is_none());
}

#[test]
fn ac3_a_say_after_refusal_asks_for_the_picked_folder_again() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let stream = begin(&mut k, &id);
    ended(&mut k, &stream, Some(format!("consent-refused({WHAT})"))).unwrap();
    k.say("page", &id, "s1", "again").unwrap();
    let intent = k.drive_begin("page", &id).unwrap();
    assert_eq!(intent.input, "again");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(intent.launch.as_deref().unwrap()).unwrap()
            ["workspace"],
        FOLDER
    );
}

#[test]
fn ac1_scratch_session_lists_no_workspace_and_bad_folders_are_refused() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start("page", "s", "scratch", "{}", "hello")
        .unwrap()
        .value;
    let stream = begin(&mut k, &id);
    let ws =
        json!({"type": "initialized", "workspace": "scratch:0123456789abcdef0123456789abcdef"});
    feed(&mut k, &stream, vec![(1, ws.to_string().into_bytes())]).unwrap();
    assert_eq!(k.list("page", None, 5).unwrap()[0].workspace, None);
    for bad in [
        "notes",
        "scratch",
        "scratch:0123456789abcdef0123456789abcdef",
    ] {
        k.host.calls.clear();
        let e = k
            .start_in_folder("page", bad, "scratch", "{}", "hello", bad)
            .unwrap_err();
        assert!(
            matches!(e, agent_kernel::KernelError::Refused(r) if r.len() == 1 && r[0].field == "folder"),
            "{bad}"
        );
        assert_eq!(k.list("page", None, 5).unwrap().len(), 1);
    }

    k.state
        .put(
            "profile/o",
            br#"{"backend":"openai","model":"gpt-5"}"#.to_vec(),
        )
        .unwrap();
    crate::fixture_access::put(&mut k.state, "access/page", br#"["o"]"#.to_vec()).unwrap();
    let e = k
        .start_in_folder("page", "openai", "o", "{}", "hello", FOLDER)
        .unwrap_err();
    assert!(
        matches!(e, agent_kernel::KernelError::Refused(r) if r.len() == 1 && r[0].field == "folder")
    );
    assert_eq!(k.list("page", None, 5).unwrap().len(), 1);
}

#[test]
fn ac1_list_shows_the_picked_path_then_the_canonical_one() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let picked = "/home/alice/link-to-notes";
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", picked)
        .unwrap()
        .value;
    assert_eq!(
        k.list("page", None, 5).unwrap()[0].workspace.as_deref(),
        Some(picked)
    );
    let stream = begin(&mut k, &id);
    let initialized = json!({"type": "initialized", "workspace": FOLDER});
    feed(
        &mut k,
        &stream,
        vec![(1, initialized.to_string().into_bytes())],
    )
    .unwrap();
    assert_eq!(
        k.list("page", None, 5).unwrap()[0].workspace.as_deref(),
        Some(FOLDER)
    );
}

#[test]
fn picked_folder_rejects_control_characters_and_oversize_paths() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    for path in ["/notes\nnew", "/notes\0new"] {
        let err = k
            .start_in_folder("page", "first", "scratch", "{}", "hello", path)
            .unwrap_err();
        assert!(
            matches!(err, agent_kernel::KernelError::Refused(r) if r.len() == 1 && r[0].field == "folder")
        );
    }
    let path = format!("/{}", "a".repeat(4096));
    let err = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", &path)
        .unwrap_err();
    assert!(matches!(err, agent_kernel::KernelError::TooLarge(4096)));
    assert!(k.list("page", None, 5).unwrap().is_empty());
    assert!(k
        .start_in_folder(
            "page",
            "fits",
            "scratch",
            "{}",
            "hello",
            &format!("/{}", "a".repeat(4095))
        )
        .is_ok());
}

#[test]
fn relaunched_stream_shows_a_new_consent_wait() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let stream = begin(&mut k, &id);
    let initialized = json!({"type": "initialized", "workspace": FOLDER});
    feed(
        &mut k,
        &stream,
        vec![(1, initialized.to_string().into_bytes())],
    )
    .unwrap();
    // The human withdraws the grant: host 19.7 ends the dependent stream with `gone`.
    ended(&mut k, &stream, Some("gone".into())).unwrap();
    k.say("page", &id, "k2", "again").unwrap();
    let next = begin(&mut k, &id);
    assert_eq!(next, stream, "direct drives keep the session identity");
    assert!(k.attach_snapshot("page", &id, 0).is_ok());
    let pending = json!({"type": "consent-pending", "what": WHAT});
    let call = feed(&mut k, &next, vec![(1, pending.to_string().into_bytes())]).unwrap();
    assert!(call
        .pushes
        .iter()
        .any(|p| p.value["state"]["activity"]["what"] == WHAT));
}

#[test]
fn interrupt_uses_the_current_launch_state() {
    for initialized in [false, true] {
        let mut k = Kernel::new(MemState::default(), FakeHost::default());
        let id = k
            .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
            .unwrap()
            .value;
        let stream = begin(&mut k, &id);
        if initialized {
            let item = json!({"type": "initialized", "workspace": FOLDER});
            feed(&mut k, &stream, vec![(1, item.to_string().into_bytes())]).unwrap();
        }

        k.host.calls.clear();
        k.interrupt("page", &id, None).unwrap();
        let record = Record::load(&mut k.state, &id).unwrap();
        assert!(record.streams.iter().all(|s| s != &stream));
        assert_eq!(record.workspace.as_deref(), initialized.then_some(FOLDER));
        assert!(matches!(
            record.turn,
            Turn::Idle {
                stop: Stop::Interrupted,
                ..
            }
        ));
        assert!(!k
            .host
            .calls
            .iter()
            .any(|call| matches!(call, HostCall::Request(_))));
    }
}

#[test]
fn interrupt_with_replacement_relaunches_while_waiting_for_consent() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let original = begin(&mut k, &id);
    let pending = json!({"type": "consent-pending", "what": WHAT});
    feed(
        &mut k,
        &original,
        vec![(1, pending.to_string().into_bytes())],
    )
    .unwrap();

    k.host.calls.clear();
    k.interrupt("page", &id, Some("instead")).unwrap();
    let rec = Record::load(&mut k.state, &id).unwrap();
    assert!(rec.streams.is_empty());
    assert!(matches!(
        rec.turn,
        Turn::Idle {
            stop: Stop::AwaitingDrive,
            ..
        }
    ));
    assert_eq!(k.queued("page", &id).unwrap()[0].input, "instead");
    assert!(!k
        .host
        .calls
        .iter()
        .any(|call| matches!(call, HostCall::Request(_))));
    assert_eq!(agent_kernel::active::Slots::load(&mut k.state).provider, 0);
    let later = k.drive_begin("page", &id).unwrap();
    assert_eq!(later.input, "instead");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(later.launch.as_deref().unwrap()).unwrap()
            ["workspace"],
        FOLDER
    );
    let before = Record::load(&mut k.state, &id).unwrap();
    assert!(matches!(
        k.drive_claude_event(
            "page",
            &original,
            later.turn - 1,
            ProviderEvent::Consent(Some(WHAT.into()))
        ),
        Err(KernelError::Busy(_))
    ));
    assert_eq!(Record::load(&mut k.state, &id).unwrap(), before);
}

#[test]
fn ac1_direct_initialization_clears_consent_and_stop_interrupts() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let stream = begin(&mut k, &id);
    item(
        &mut k,
        &stream,
        agent_kernel::ProviderEvent::Consent(Some(WHAT.into())),
    )
    .unwrap();
    item(
        &mut k,
        &stream,
        agent_kernel::ProviderEvent::Workspace(FOLDER.into()),
    )
    .unwrap();
    let init = item(&mut k, &stream, ProviderEvent::Consent(None)).unwrap();
    // Initialization clears the consent wait the page shows.
    assert!(init.pushes.iter().any(|p| p.value["type"] == "turn"
        && p.value["state"].get("activity").is_none_or(|a| a.is_null())));

    let late = item(
        &mut k,
        &stream,
        agent_kernel::ProviderEvent::Consent(Some(WHAT.into())),
    )
    .unwrap();
    assert!(late.pushes.is_empty());

    assert!(k.state.get(&format!("stream/{stream}")).is_none());
    assert_eq!(
        Record::load(&mut k.state, &id)
            .unwrap()
            .workspace
            .as_deref(),
        Some(FOLDER)
    );
    k.interrupt("page", &id, None).unwrap();
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
}

#[test]
fn ac2_orphan_legacy_consent_key_cannot_steer_a_direct_drive() {
    for (marker, last) in [(None, 0), (None, 1), (Some(false), 0), (Some(false), 1)] {
        let mut k = Kernel::new(MemState::default(), FakeHost::default());
        let id = k
            .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
            .unwrap()
            .value;
        let stream = begin(&mut k, &id);
        let mut stored = json!({"session": id, "kind": "provider", "last": last, "consent": WHAT});
        if let Some(marker) = marker {
            stored["launching"] = json!(marker);
        }
        k.state
            .put(
                &format!("stream/{stream}"),
                serde_json::to_vec(&stored).unwrap(),
            )
            .unwrap();
        k.host.calls.clear();

        k.interrupt("page", &id, None).unwrap();

        assert!(!k
            .host
            .calls
            .iter()
            .any(|call| matches!(call, HostCall::Request(_))));
        assert!(matches!(
            Record::load(&mut k.state, &id).unwrap().turn,
            Turn::Idle {
                stop: Stop::Interrupted,
                ..
            }
        ));
        assert!(
            k.state.get(&format!("stream/{stream}")).is_some(),
            "orphan key is not trusted"
        );
    }
}

#[test]
fn orphan_legacy_keys_without_consent_cannot_steer_a_direct_drive() {
    for last in [0, 1] {
        let mut k = Kernel::new(MemState::default(), FakeHost::default());
        let id = k
            .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
            .unwrap()
            .value;
        let stream = begin(&mut k, &id);
        let stored = json!({"session": id, "kind": "provider", "last": last});
        k.state
            .put(
                &format!("stream/{stream}"),
                serde_json::to_vec(&stored).unwrap(),
            )
            .unwrap();
        k.host.calls.clear();

        k.interrupt("page", &id, None).unwrap();

        assert!(!k
            .host
            .calls
            .iter()
            .any(|call| matches!(call, HostCall::Request(_))));
        assert!(matches!(
            Record::load(&mut k.state, &id).unwrap().turn,
            Turn::Idle {
                stop: Stop::Interrupted,
                ..
            }
        ));
        assert!(
            k.state.get(&format!("stream/{stream}")).is_some(),
            "orphan key is not trusted"
        );
    }
}

#[test]
fn ac3_read_drains_owed_work_only_after_success() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start("page", "first", "scratch", "{}", "hello")
        .unwrap()
        .value;
    let mut slots = agent_kernel::active::Slots::load(&mut k.state);
    slots.drain_owed = true;
    slots.save(&mut k.state).unwrap();

    assert!(k.read("outsider", &id, 0, None, 1).is_err());
    assert!(agent_kernel::active::Slots::load(&mut k.state).drain_owed);
    k.read("page", &id, 0, None, 1).unwrap();
    // `read` does not drain: the wrapper's `run_client` does, after a successful call (S180-2).
    assert!(agent_kernel::active::Slots::load(&mut k.state).drain_owed);
    k.drain_owed();
    assert!(!agent_kernel::active::Slots::load(&mut k.state).drain_owed);
}

#[test]
fn late_consent_line_after_initialized_is_ignored() {
    let mut k = Kernel::new(MemState::default(), FakeHost::default());
    let id = k
        .start_in_folder("page", "first", "scratch", "{}", "hello", FOLDER)
        .unwrap()
        .value;
    let stream = begin(&mut k, &id);
    let pending = json!({"type": "consent-pending", "what": WHAT}).to_string();
    let initialized = json!({"type": "initialized", "workspace": FOLDER}).to_string();
    feed(&mut k, &stream, vec![(1, pending.clone().into_bytes())]).unwrap();
    feed(&mut k, &stream, vec![(2, initialized.into_bytes())]).unwrap();
    let late = feed(&mut k, &stream, vec![(3, pending.into_bytes())]).unwrap();
    assert!(
        late.pushes.is_empty(),
        "late line published {:?}",
        late.pushes
    );
    assert!(k.state.get(&format!("stream/{stream}")).is_none());
    k.interrupt("page", &id, None).unwrap();
    assert!(matches!(
        Record::load(&mut k.state, &id).unwrap().turn,
        Turn::Idle {
            stop: Stop::Interrupted,
            ..
        }
    ));
}
