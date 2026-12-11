//! AGT-J7 on the fakes (S170-4; TECHNICAL case 86, the kernel half): each step one wrapper call,
//! as the component makes it (`call::run`, the access stream's items through `map::sink_items`),
//! on a fake host that plays TECHNICAL 15's `agent-access` and `caller.connection` (the fake
//! answers dev 19.9 will give), a stand-in client `local/factory` and the fake `claude` provider.

use agent_kernel::call::{self, CallKernel};
use agent_kernel::manage::{AccessQuestion, OfferedProfile, Standing};
use agent_kernel::{FakeHost, HostCall, KernelError, MemState};
use agent_mod::map;

const CLIENT: &str = "local/factory";
const IMPLEMENTER: &str = r#"{"backend":"claude","tools":["Read","Edit","Bash"],"sandbox":{"enabled":true,"network":{"allowedDomains":["github.com"]}}}"#;
const IMPLEMENTER_2: &str = r#"{"backend":"claude","tools":["Read","Edit","Bash"],"sandbox":{"enabled":true,"network":{"allowedDomains":["github.com","crates.io"]}}}"#;
const IMPLEMENTER_EDIT: &str = r#"{"backend":"claude","tools":["Read","Edit","Bash"],"deny":["Bash(rm:*)"],"sandbox":{"enabled":true,"network":{"allowedDomains":["github.com","crates.io"]}}}"#;
const REVIEWER: &str = r#"{"backend":"openai","model":"gpt-5"}"#;

struct World {
    st: Option<MemState>,
    h: Option<FakeHost>,
}

impl World {
    fn new() -> Self {
        World {
            st: Some(MemState::new()),
            h: Some(FakeHost {
                generation: 1,
                connection_id: Some("conn-alice".into()),
                ..FakeHost::default()
            }),
        }
    }
    /// One exported call of the component.
    fn call<T>(
        &mut self,
        f: impl FnOnce(&mut CallKernel<MemState, FakeHost>) -> Result<T, KernelError>,
    ) -> Result<T, KernelError> {
        let (r, st, h) = call::run(self.st.take().unwrap(), self.h.take().unwrap(), f);
        self.st = Some(st);
        self.h = Some(h);
        r
    }
    fn host(&mut self) -> &mut FakeHost {
        self.h.as_mut().unwrap()
    }
    /// The last question the kernel asked the host.
    fn last_ask(&mut self) -> (AccessQuestion, String) {
        self.host()
            .calls
            .iter()
            .rev()
            .find_map(|c| match c {
                HostCall::AccessAsk { question, stream } => {
                    Some((question.clone(), stream.clone()))
                }
                _ => None,
            })
            .expect("a question")
    }
    /// The fake answer `granted` (2.1): one item, then `closed` (a `manage` stream stays open).
    fn grant(&mut self, stream: &str, close: bool) {
        let s = stream.to_string();
        self.call(|k| map::sink_items(k, &s, vec![(1, br#"{"type":"granted"}"#.to_vec())]))
            .unwrap();
        if close {
            self.call(|k| map::sink_ended(k, &s, None)).unwrap();
        }
    }
    /// The fake answer `refused`: the stream ends `consent-refused`.
    fn refuse(&mut self, stream: &str) {
        let s = stream.to_string();
        self.call(|k| map::sink_ended(k, &s, Some("consent-refused(profile)".into())))
            .unwrap();
    }
    fn client_profiles(&mut self) -> Vec<String> {
        self.call(|k| Ok(k.profiles(CLIENT)))
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .filter(|n| n != "scratch")
            .collect()
    }
    fn start(&mut self, key: &str, profile: &str) -> Result<String, KernelError> {
        self.call(|k| k.start(CLIENT, key, profile, "{}", "work").map(|c| c.value))
    }
    fn offer(&mut self, name: &str, text: &str) -> String {
        self.call(|k| k.manage_offers("page", 0, 16))
            .unwrap()
            .into_iter()
            .find(|o| o.name == name && o.digest == agent_kernel::access::digest(text.as_bytes()))
            .unwrap_or_else(|| panic!("offer {name}"))
            .digest
    }
    fn adopt(&mut self, name: &str, text: &str) {
        let digest = self.offer(name, text);
        let before = self.stored();
        self.call(|k| k.manage_adopt("page", name, &digest, name))
            .unwrap();
        assert_eq!(
            self.stored(),
            before,
            "adopt stores nothing before the grant"
        );
        let (q, s) = self.last_ask();
        match q {
            AccessQuestion::Store { profile, text } => {
                assert_eq!(profile, name);
                assert!(text.contains("Adopted from an offer"), "{text}");
            }
            q => panic!("{q:?}"),
        }
        self.grant(&s, true);
    }
    /// The stored profiles as (name, digest, linked to an offer).
    fn stored(&mut self) -> Vec<(String, String, bool)> {
        self.call(|k| k.manage_profiles("page", None, 64))
            .unwrap()
            .into_iter()
            .map(|p| (p.name, p.digest, p.offer.is_some()))
            .collect()
    }
    fn allow(&mut self) -> (String, String) {
        let before = self.client_profiles();
        self.call(|k| k.manage_allow("page", CLIENT, "implementer"))
            .unwrap();
        assert_eq!(
            self.client_profiles(),
            before,
            "allow grants nothing before the answer"
        );
        match self.last_ask() {
            (AccessQuestion::Allow { client, reach, .. }, s) => {
                assert_eq!(client, CLIENT);
                (reach, s)
            }
            q => panic!("{q:?}"),
        }
    }
    fn refused(r: Result<String, KernelError>, reason: &str) {
        match r {
            Err(KernelError::Refused(list)) => {
                assert!(list.iter().any(|x| x.reason == reason), "{list:?}")
            }
            other => panic!("expected refused ({reason}): {other:?}"),
        }
    }
    fn turn_active(&mut self, session: &str) -> bool {
        let id = session.to_string();
        let list = self.call(|k| k.list(CLIENT, None, 64)).unwrap();
        let row = list.into_iter().find(|s| s.id == id).expect("listed");
        !row.turn.contains("idle")
    }
}

#[test]
fn agt_j7_on_the_fakes() {
    let mut w = World::new();
    w.host().offered_profiles = vec![
        OfferedProfile {
            name: "implementer".into(),
            description: "Claude with file tools, shell and web".into(),
            profile: IMPLEMENTER.into(),
        },
        OfferedProfile {
            name: "reviewer".into(),
            description: "ChatGPT, no tools".into(),
            profile: REVIEWER.into(),
        },
    ];

    // AC1: the factory lists no profile, and joins `clients` by its own call; a page with no
    // lease reads no profile; the client never reaches `manage`.
    assert!(w.client_profiles().is_empty());
    assert!(matches!(
        w.call(|k| k.manage_profiles("page", None, 64)),
        Err(KernelError::NotOwner)
    ));
    assert!(matches!(
        w.call(|k| k.manage_open(CLIENT)),
        Err(KernelError::NotOwner)
    ));

    // AC2: she opens the manager; the fake grants it; the lease lets the page read.
    let code = w.call(|k| k.manage_open("page")).unwrap();
    assert_eq!(code.len(), 6);
    let (q, lease) = w.last_ask();
    assert_eq!(q, AccessQuestion::Manage);
    w.grant(&lease, false);
    assert!(w
        .call(|k| k.manage_profiles("page", None, 64))
        .unwrap()
        .is_empty());
    let offers = w.call(|k| k.manage_offers("page", 0, 16)).unwrap();
    assert_eq!(offers.len(), 2, "both offers, which name no source");

    // AC3: she adopts both (each a granted `store`); the factory still lists none.
    w.adopt("implementer", IMPLEMENTER);
    w.adopt("reviewer", REVIEWER);
    let stored = w.call(|k| k.manage_profiles("page", None, 64)).unwrap();
    assert_eq!(stored.len(), 2);
    assert!(stored
        .iter()
        .all(|p| p.offer.is_some() && !p.stale && !p.gone));
    assert!(w.client_profiles().is_empty());

    // AC4: she allows "implementer" (granted) and refuses "reviewer".
    let (reach, s) = w.allow();
    assert!(reach.contains("Claude Code"), "{reach}");
    w.grant(&s, true);
    w.call(|k| k.manage_allow("page", CLIENT, "reviewer"))
        .unwrap();
    let (_, s) = w.last_ask();
    w.refuse(&s);
    assert_eq!(w.client_profiles(), ["implementer"]);
    let first = w.start("k1", "implementer").unwrap();
    World::refused(
        w.start("k2", "reviewer"),
        "this client may not use this profile",
    );

    // AC5: the factory changes its offer; the manager's collect marks the adoption stale, and
    // the implementer gets no new work and its next start is refused.
    w.host().offered_profiles[0].profile = IMPLEMENTER_2.into();
    w.call(|k| k.manage_offers("page", 0, 16)).unwrap();
    let clients = w.call(|k| k.manage_clients("page", None, 16)).unwrap();
    let factory = clients.iter().find(|c| c.identity == CLIENT).unwrap();
    assert_eq!(factory.allowed[0].standing, Standing::Stale);
    World::refused(w.start("k3", "implementer"), "its offer changed");
    assert!(w.client_profiles().is_empty());

    // AC6: she adopts again and allows again; the question names the changed fields.
    w.adopt("implementer", IMPLEMENTER_2);
    let (reach, s) = w.allow();
    assert!(
        reach.contains(&format!("Changed since the version {CLIENT} has: sandbox")),
        "{reach}"
    );
    w.grant(&s, true);
    let first_say = first.clone();
    assert!(
        matches!(
            w.call(|k| k.say(CLIENT, &first_say, "k4", "more").map(|c| c.value)),
            Err(KernelError::Refused(_))
        ),
        "the implementer started before stays refused"
    );
    let second = w.start("k5", "implementer").unwrap();

    // AC7: she edits it to add a deny rule (a granted `store` naming the field); the profile is
    // hers, no longer linked; the next start is refused until she allows the edited version.
    w.call(|k| k.manage_put_profile("page", "implementer", IMPLEMENTER_EDIT))
        .unwrap();
    match w.last_ask() {
        (AccessQuestion::Store { text, .. }, s) => {
            assert!(text.contains("Changed: deny"), "{text}");
            w.grant(&s, true);
        }
        q => panic!("{q:?}"),
    }
    let stored = w.call(|k| k.manage_profiles("page", None, 64)).unwrap();
    assert!(stored
        .iter()
        .find(|p| p.name == "implementer")
        .unwrap()
        .offer
        .is_none());
    World::refused(
        w.start("k6", "implementer"),
        "changed since the participant allowed it",
    );
    let (reach, s) = w.allow();
    assert!(reach.contains("deny"), "{reach}");
    w.grant(&s, true);
    let third = w.start("k7", "implementer").unwrap();
    assert!(
        !w.turn_active(&third),
        "start prepares an awaiting-drive turn"
    );
    let intent = w.call(|k| k.drive_begin(CLIENT, &third)).unwrap();
    assert_eq!(intent.session, third);
    assert!(w.turn_active(&third));

    // AC8: she withdraws the implementer and closes the page; the turn stops anyway (the
    // kernel's own timer finishes what the call left) and its next input is refused.
    let left = w
        .call(|k| k.manage_withdraw("page", CLIENT, "implementer"))
        .unwrap();
    w.call(|k| map::sink_ended(k, &lease, None)).unwrap(); // the page connection closes
    for _ in 0..4 {
        if !w.turn_active(&third) {
            break;
        }
        w.call(|k| {
            k.timer("withdraw");
            Ok(())
        })
        .unwrap();
    }
    assert!(
        !w.turn_active(&third),
        "stopped (left {left} for the timer)"
    );
    let t = third.clone();
    assert!(matches!(
        w.call(|k| k.say(CLIENT, &t, "k8", "more").map(|c| c.value)),
        Err(KernelError::Refused(_))
    ));
    let _ = second;

    // AC9: with the lease gone, the page reads no profile, and nothing the client did wrote one.
    assert!(matches!(
        w.call(|k| k.manage_profiles("page", None, 64)),
        Err(KernelError::NotOwner)
    ));
    assert!(w.client_profiles().is_empty());
}
