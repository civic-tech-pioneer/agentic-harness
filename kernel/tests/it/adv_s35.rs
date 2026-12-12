//! Adversary, S35: a later launch (9.5) is built from the stored profile with no check (9.2, 11).

use agent_kernel::active::Slots;
use agent_kernel::*;

const P: &str =
    r#"{"backend":"claude","model":"sonnet","tools":["Read"],"deny":["Read(./secret/**)"]}"#;
const IN: &str = r#"[{"type":"text","text":"hello"}]"#;
const WS: &str = "scratch:0123456789abcdef0123456789abcdef";

fn kernel() -> Kernel<MemState, FakeHost> {
    let mut st = MemState::default();
    st.put("profile/p", P.as_bytes().to_vec()).unwrap();
    crate::fixture_access::put(&mut st, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    Kernel::new(
        st,
        FakeHost {
            generation: 1,
            now: 1000,
            ..FakeHost::default()
        },
    )
}

/// A session of `p` whose provider stream has ended: its next `say` launches again.
fn released(k: &mut Kernel<MemState, FakeHost>) -> String {
    let id = k.start("alice", "k1", "p", "{}", IN).unwrap().value;
    let turn = k.drive_begin("alice", &id).unwrap().turn;
    k.drive_claude_event("alice", &id, turn, ProviderEvent::Workspace(WS.into()))
        .unwrap();
    k.drive_end("alice", &id, turn, DriveOutcome::Completed)
        .unwrap();
    k.host.calls.clear();
    id
}

/// The participant's profile now says `deny` in a shape `check` refuses (a bare string). `start`
/// refuses it; the relaunch of a running session drops the deny and keeps the tools.
#[test]
fn adv_s35_relaunch_drops_a_deny_check_would_refuse() {
    let mut k = kernel();
    let id = released(&mut k);
    let edited =
        r#"{"backend":"claude","model":"sonnet","tools":["Read"],"deny":"Read(./secret/**)"}"#;
    k.state
        .put("profile/p", edited.as_bytes().to_vec())
        .unwrap();
    assert!(
        matches!(
            k.start("alice", "k2", "p", "{}", IN),
            Err(KernelError::Refused(_))
        ),
        "start refuses the edited profile"
    );
    k.host.calls.clear();
    k.say("alice", &id, "s1", "again").unwrap();
    assert!(matches!(
        k.drive_begin("alice", &id),
        Err(KernelError::Refused(_))
    ));
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::StartProvider { .. })));
}

/// The refuse table (4.2): Bash needs a sandbox. `start` refuses such a profile; the relaunch of
/// a running session launches Bash with no sandbox.
#[test]
fn adv_s35_relaunch_skips_the_refuse_table() {
    let mut k = kernel();
    let id = released(&mut k);
    let edited = r#"{"backend":"claude","model":"sonnet","tools":["Read","Bash"]}"#;
    k.state
        .put("profile/p", edited.as_bytes().to_vec())
        .unwrap();
    assert!(matches!(
        k.start("alice", "k2", "p", "{}", IN),
        Err(KernelError::Refused(_))
    ));
    k.host.calls.clear();
    k.say("alice", &id, "s1", "again").unwrap();
    assert!(matches!(
        k.drive_begin("alice", &id),
        Err(KernelError::Refused(_))
    ));
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::StartProvider { .. })));
}

fn dump(k: &Kernel<MemState, FakeHost>) -> Vec<(String, Vec<u8>)> {
    k.state
        .entries()
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect()
}

#[test]
fn ac2_a_refused_relaunch_by_drive_keeps_queued_inputs_and_starts_nothing() {
    let mut k = kernel();
    let id = released(&mut k);
    let edited = r#"{"backend":"claude","model":"sonnet","tools":["Read","Bash"]}"#;
    k.state
        .put("profile/p", edited.as_bytes().to_vec())
        .unwrap();
    let want = match k.start("alice", "k2", "p", "{}", IN) {
        Err(KernelError::Refused(r)) => r,
        other => panic!("{other:?}"),
    };
    k.host.calls.clear();
    k.say("alice", &id, "s1", "again").unwrap();
    let before = dump(&k);
    match k.drive_begin("alice", &id) {
        Err(KernelError::Refused(r)) => assert_eq!(r, want),
        other => panic!("{other:?}"),
    }
    assert_eq!(dump(&k), before);
    k.interrupt("alice", &id, Some(IN)).unwrap();
    assert_eq!(k.queued("alice", &id).unwrap().len(), 2);
    match k.drive_begin("alice", &id) {
        Err(KernelError::Refused(r)) => assert_eq!(r, want),
        other => panic!("{other:?}"),
    }
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::StartProvider { .. })));
}

#[test]
fn ac4_a_stored_profile_scratch_needs_access_page() {
    let mut k = kernel();
    k.state
        .put("profile/scratch", br#"{"model":"haiku"}"#.to_vec())
        .unwrap();
    assert!(matches!(
        k.start("page", "k1", "scratch", "{}", IN),
        Err(KernelError::Refused(r)) if r[0].field == "profile"
    ));
    crate::fixture_access::put(&mut k.state, "access/page", br#"["scratch"]"#.to_vec()).unwrap();
    k.start("page", "k2", "scratch", "{}", IN).unwrap();
}

/// An edited profile is refused before relaunch, even when its new backend differs from the
/// session's backend.
#[test]
fn validator_edited_profile_refuses_before_relaunch() {
    let mut k = kernel();
    let id = released(&mut k);
    let edited = r#"{"backend":"openai","model":"gpt-5","ask-expiry":30}"#;
    k.state
        .put("profile/p", edited.as_bytes().to_vec())
        .unwrap();
    k.say("alice", &id, "s1", "again").unwrap();
    match k.drive_begin("alice", &id) {
        Err(KernelError::Refused(r)) => assert_eq!(
            (r[0].field.as_str(), r[0].reason.as_str()),
            ("profile", "changed since the participant allowed it")
        ),
        other => panic!("{other:?}"),
    }
    assert!(!k
        .host
        .calls
        .iter()
        .any(|c| matches!(c, HostCall::StartProvider { .. })));
}
