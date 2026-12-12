use agent_kernel::active::Slots;
use agent_kernel::manage::OfferedProfile;
use agent_kernel::*;
use serde_json::json;

const P: &str = r#"{"mode":"manual","tools":["Read"],"max-turns":20}"#;
const P2: &str = r#"{"mode":"manual","tools":["Read","Grep"],"max-turns":20}"#;

fn grant(k: &mut Kernel<MemState, FakeHost>) {
    let pending: Vec<String> =
        serde_json::from_slice(&k.state.get("access-asks").unwrap()).unwrap();
    assert_eq!(pending.len(), 1, "{pending:?}");
    let stream = &pending[0];
    k.manage_on_item(stream, &json!({"type":"granted"}));
    k.manage_on_ended(stream);
}

#[test]
fn regress_s168_say_on_edited_profile_says_changed() {
    let mut st = MemState::new();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    let mut k = Kernel::new(
        st,
        FakeHost {
            generation: 1,
            connection_id: Some("k1".into()),
            ..FakeHost::default()
        },
    );
    k.manage_open("page").unwrap();
    k.manage_on_item("t1", &json!({"type":"granted"}));
    k.manage_put_profile("page", "p", P).unwrap();
    grant(&mut k);
    k.profiles("local/c");
    k.manage_allow("page", "local/c", "p").unwrap();
    grant(&mut k);
    let id = k.start("local/c", "k", "p", "{}", "hi").unwrap().value;
    k.drive_begin("local/c", &id).unwrap();
    k.manage_put_profile("page", "p", P2).unwrap();
    grant(&mut k);
    assert_eq!(
        k.check_named("local/c", "p", "{}")[0].reason,
        "changed since the participant allowed it"
    );
    let reason = match k.say("local/c", &id, "q", "more").unwrap_err() {
        KernelError::Refused(r) => r[0].reason.clone(),
        e => panic!("{e:?}"),
    };
    assert_eq!(reason, "changed since the participant allowed it");
}

#[test]
fn stale_profile_disappears_and_requires_readoption_and_reallow() {
    let mut st = MemState::new();
    Slots {
        boot: 1,
        ..Slots::default()
    }
    .save(&mut st)
    .unwrap();
    let mut k = Kernel::new(
        st,
        FakeHost {
            generation: 1,
            connection_id: Some("k1".into()),
            offered_profiles: vec![OfferedProfile {
                name: "suggested".into(),
                description: "d".into(),
                profile: P.into(),
            }],
            ..FakeHost::default()
        },
    );
    k.profiles("local/c");
    k.manage_open("page").unwrap();
    k.manage_on_item("t1", &json!({"type":"granted"}));
    k.manage_adopt("page", "suggested", &access::digest(P.as_bytes()), "mine")
        .unwrap();
    grant(&mut k);
    k.manage_allow("page", "local/c", "mine").unwrap();
    grant(&mut k);
    k.host.offered_profiles[0].profile = P2.into();
    k.manage_offers("page", 0, 16).unwrap();
    assert_eq!(
        k.check_named("local/c", "mine", "{}")[0].reason,
        "its offer changed" // AGT-F-2 a changed offer is not used until adopted again
    );
    assert!(k.profiles("local/c").iter().all(|p| p.name != "mine"));
    k.manage_adopt("page", "suggested", &access::digest(P2.as_bytes()), "mine")
        .unwrap();
    grant(&mut k);
    let reason = match k.start("local/c", "old", "mine", "{}", "hi") {
        Err(KernelError::Refused(rs)) => rs[0].reason.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(reason, "changed since the participant allowed it"); // AGT-F-56 a changed profile gives no work until allowed again
    k.manage_allow("page", "local/c", "mine").unwrap();
    grant(&mut k);
    assert!(k.check_named("local/c", "mine", "{}").is_empty());
}
