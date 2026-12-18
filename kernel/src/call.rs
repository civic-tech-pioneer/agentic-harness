//! One exported call of the WASM wrapper (TECHNICAL 2.1, "A failed call commits nothing", S32 R1):
//! the kernel runs over a `Buffered` state, the host's `new_id` keeps its counter in the same
//! buffer, and `Ok` commits the writes while `Err` drops them, and with them the call's timers (a
//! refused call arms nothing that writes later, S35 r1 F1.1). Host-independent, so the wrapper's
//! rule is tested natively.

use crate::sessions::{Host, Kernel, Outcome, Request, Started, StreamError, Tool};
use crate::state::{Buffered, State, StateError, TooLarge, TryState};
use crate::KernelError;
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// The key of the session id counter (`s1`, `s2`, ...).
pub const NEXT_ID: &str = "next-id";

type Buf<S> = Rc<RefCell<Buffered<S>>>;

/// The kernel's state for one call: the shared buffer.
pub struct CallState<S: State>(Buf<S>);

impl<S: State> State for CallState<S> {
    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.0.borrow_mut().get(key)
    }
    fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
        self.0.borrow_mut().put(key, value)
    }
    fn delete(&mut self, key: &str) {
        self.0.borrow_mut().delete(key)
    }
}

impl<S: State + TryState> TryState for CallState<S> {
    fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError> {
        self.0.borrow_mut().try_get(key)
    }
    fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
        self.0.borrow_mut().try_put(key, value)
    }
    fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
        self.0.borrow_mut().try_delete(key)
    }
    fn try_commit(&mut self) -> Result<(), StateError> {
        self.0.borrow_mut().try_commit()
    }
}

/// A timer call the call holds until it commits.
enum Timer {
    After(String, u64),
    Cancel(String),
}

/// The kernel's host for one call: `inner` for everything but `new_id`, which counts in the
/// call's buffer, and the timers, which wait for the call's `Ok`.
pub struct CallHost<S: State + TryState, H: Host> {
    buf: Buf<S>,
    state_error: Rc<RefCell<Option<StateError>>>,
    timers: Vec<Timer>,
    pub inner: H,
}

impl<S: State + TryState, H: Host> CallHost<S, H> {
    fn fence(&mut self) -> Result<(), StateError> {
        if let Some(error) = self.state_error.borrow().as_ref() {
            return Err(error.clone());
        }
        if let Err(error) = self.buf.borrow_mut().flush() {
            *self.state_error.borrow_mut() = Some(error.clone());
            return Err(error);
        }
        Ok(())
    }
}

impl<S: State + TryState, H: Host> Host for CallHost<S, H> {
    fn generation(&mut self) -> u64 {
        self.inner.generation()
    }
    fn now(&mut self) -> u64 {
        self.inner.now()
    }
    fn new_id(&mut self) -> String {
        let mut b = self.buf.borrow_mut();
        let n = b
            .get(NEXT_ID)
            .and_then(|v| String::from_utf8(v).ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(1);
        let _ = b.put(NEXT_ID, (n + 1).to_string().into_bytes());
        format!("s{n}")
    }
    fn timer_after(&mut self, id: &str, delay_ms: u64) {
        self.timers.push(Timer::After(id.to_string(), delay_ms));
    }
    fn timer_cancel(&mut self, id: &str) {
        self.timers.push(Timer::Cancel(id.to_string()));
    }
    fn timer_firing_origin(&mut self) -> Option<String> {
        self.inner.timer_firing_origin()
    }
    fn connection(&mut self) -> Option<String> {
        self.inner.connection()
    }
    fn access_ask(
        &mut self,
        question: crate::manage::AccessQuestion,
    ) -> Result<String, crate::manage::AccessError> {
        self.fence()
            .map_err(|_| crate::manage::AccessError::NoMod)?;
        self.inner.access_ask(question)
    }
    fn offers_profiles(&mut self) -> Vec<crate::manage::OfferedProfile> {
        if self.fence().is_err() {
            return Vec::new();
        }
        self.inner.offers_profiles()
    }
    fn offers_skills(&mut self) -> Result<Vec<crate::skill_offers::OfferedSkill>, String> {
        self.fence().map_err(|error| format!("state: {error:?}"))?;
        self.inner.offers_skills()
    }
    fn request(&mut self, r: Request) {
        if self.fence().is_err() {
            return;
        }
        self.inner.request(r)
    }
    fn open_stream(&mut self) -> Result<String, StreamError> {
        self.fence().map_err(|_| StreamError::Full)?;
        self.inner.open_stream()
    }
    fn start_provider(&mut self, launch: &str, input: &str) -> Result<Started, String> {
        self.fence().map_err(|error| format!("state: {error:?}"))?;
        self.inner.start_provider(launch, input)
    }
    fn cancel_stream(&mut self, stream: &str) {
        if self.fence().is_err() {
            return;
        }
        self.inner.cancel_stream(stream)
    }
    fn push(&mut self, stream: &str, value: Value) -> Result<(), StreamError> {
        self.fence().map_err(|_| StreamError::Full)?;
        self.inner.push(stream, value)
    }
    fn close_stream(&mut self, stream: &str, outcome: Outcome) {
        if self.fence().is_err() {
            return;
        }
        self.inner.close_stream(stream, outcome)
    }
    fn resume_stream(&mut self, stream: &str) {
        if self.fence().is_err() {
            return;
        }
        self.inner.resume_stream(stream)
    }
    fn https_start(&mut self, request: &str) -> Result<String, String> {
        self.fence().map_err(|error| format!("state: {error:?}"))?;
        self.inner.https_start(request)
    }
    fn tools_open(&mut self, toolsets: &[String]) -> Result<String, String> {
        self.fence().map_err(|error| format!("state: {error:?}"))?;
        self.inner.tools_open(toolsets)
    }
    fn tools_describe(&mut self, handle: &str) -> Result<Vec<Tool>, String> {
        self.fence().map_err(|error| format!("state: {error:?}"))?;
        self.inner.tools_describe(handle)
    }
    fn tools_call(
        &mut self,
        handle: &str,
        key: &str,
        tool: &str,
        args: &str,
    ) -> Result<String, String> {
        self.fence().map_err(|error| format!("state: {error:?}"))?;
        self.inner.tools_call(handle, key, tool, args)
    }
    fn tools_close(&mut self, handle: &str) {
        if self.fence().is_err() {
            return;
        }
        self.inner.tools_close(handle)
    }
}

/// The kernel one call runs.
pub type CallKernel<S, H> = Kernel<CallState<S>, CallHost<S, H>>;

/// Runs one crate call over `state` and `host`: `Ok` commits the buffered writes in order, then
/// sets and cancels the call's timers in order; `Err` drops both. Other host calls go out as the
/// crate makes them. Gives the state and the host back.
pub fn run<S: State + TryState, H: Host, T>(
    state: S,
    host: H,
    f: impl FnOnce(&mut CallKernel<S, H>) -> Result<T, KernelError>,
) -> (Result<T, KernelError>, S, H) {
    let buf: Buf<S> = Rc::new(RefCell::new(Buffered::new(state)));
    let state_error = Rc::new(RefCell::new(None));
    let mut k = Kernel::new(
        CallState(buf.clone()),
        CallHost {
            buf: buf.clone(),
            state_error: state_error.clone(),
            timers: Vec::new(),
            inner: host,
        },
    );
    let r = f(&mut k);
    drop(k.state);
    let CallHost {
        buf: held,
        state_error: held_error,
        timers,
        inner: mut host,
    } = k.host;
    drop(held);
    drop(held_error);
    let Ok(cell) = Rc::try_unwrap(buf) else {
        unreachable!("the kernel is dropped")
    };
    let b = cell.into_inner();
    if let Err(error) = b.check() {
        return (Err(KernelError::State(error)), b.discard(), host);
    }
    if let Some(error) = state_error.borrow_mut().take() {
        return (Err(KernelError::State(error)), b.discard(), host);
    }
    if r.is_err() {
        return (r, b.discard(), host);
    }
    let state = match b.commit_fallible() {
        Ok(state) => state,
        Err((error, state)) => return (Err(KernelError::State(error)), state, host),
    };
    for t in timers {
        match t {
            Timer::After(id, ms) => host.timer_after(&id, ms),
            Timer::Cancel(id) => host.timer_cancel(&id),
        }
    }
    (r, state, host)
}

#[cfg(test)]
mod fallible_tests {
    use super::*;
    use crate::sessions::FakeHost;
    use crate::state::{MemState, StateError, TryState};

    #[test]
    fn s576_ac7_call_host_forwards_skill_collect() {
        let mut state = MemState::new();
        crate::manage::put(
            &mut state,
            "manage-lease",
            &crate::manage::BoundStream {
                stream: "lease".into(),
                connection: "c".into(),
            },
        );
        let host = FakeHost {
            connection_id: Some("c".into()),
            offered_skills: vec![crate::skill_offers::OfferedSkill {
                name: "research".into(),
                description: "Find sources".into(),
                files: vec![crate::skill_offers::SkillFile {
                    path: "SKILL.md".into(),
                    content: "---\nname: research\ndescription: Find sources\n---\nRead.\n".into(),
                }],
            }],
            ..FakeHost::default()
        };
        let (result, _, host) = run(state, host, |k| k.manage_skill_offers("page", 0, 16));
        assert_eq!(result.unwrap()[0].name, "research");
        assert!(host
            .calls
            .iter()
            .any(|c| matches!(c, crate::sessions::HostCall::OffersSkills)));
    }

    #[derive(Default)]
    struct LatchedRead {
        inner: MemState,
        error: Option<StateError>,
    }
    impl State for LatchedRead {
        fn get(&mut self, _key: &str) -> Option<Vec<u8>> {
            self.error = Some(StateError::Refused("read".into()));
            None
        }
        fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
            self.inner.put(key, value)
        }
        fn delete(&mut self, key: &str) {
            self.inner.delete(key);
        }
    }
    impl TryState for LatchedRead {
        fn check(&self) -> Result<(), StateError> {
            self.error.clone().map_or(Ok(()), Err)
        }
        fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError> {
            let _ = self.get(key);
            self.check().map(|()| None)
        }
        fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
            self.check()?;
            self.put(key, value)
                .map_err(|error| StateError::TooLarge(error.0))
        }
        fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
            self.check()?;
            self.delete(key);
            Ok(())
        }
        fn try_commit(&mut self) -> Result<(), StateError> {
            self.check()
        }
    }

    #[test]
    fn ac1_real_start_read_refusal_fails_closed_before_effect() {
        let (result, _, host) = run(LatchedRead::default(), FakeHost::default(), |kernel| {
            kernel
                .start("alice", "k1", "p", "{}", "hello")
                .map(|call| call.value)
        });
        assert!(
            matches!(result, Err(KernelError::State(StateError::Refused(ref cause))) if cause == "read")
        );
        assert!(!host.calls.iter().any(|call| matches!(
            call,
            crate::sessions::HostCall::StartProvider { .. } | crate::sessions::HostCall::Request(_)
        )));
    }

    #[test]
    fn ac1_void_host_effect_is_suppressed_after_read_refusal() {
        let (result, _, host) = run(LatchedRead::default(), FakeHost::default(), |kernel| {
            let _ = kernel.state.get("profile/p");
            kernel.host.request(Request::Cancel {
                session: "s".into(),
                stream: "p".into(),
            });
            Ok(())
        });
        assert!(matches!(
            result,
            Err(KernelError::State(StateError::Refused(_)))
        ));
        assert!(host.calls.is_empty());
    }

    #[derive(Default)]
    struct RejectCommit(MemState);

    #[derive(Default)]
    struct RejectWrite(MemState);
    impl State for RejectWrite {
        fn get(&mut self, key: &str) -> Option<Vec<u8>> {
            self.0.get(key)
        }
        fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
            self.0.put(key, value)
        }
        fn delete(&mut self, key: &str) {
            self.0.delete(key)
        }
    }
    impl TryState for RejectWrite {
        fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError> {
            Ok(self.get(key))
        }
        fn try_put(&mut self, _key: &str, _value: Vec<u8>) -> Result<(), StateError> {
            Err(StateError::Refused("write".into()))
        }
        fn try_delete(&mut self, _key: &str) -> Result<(), StateError> {
            Err(StateError::Refused("delete".into()))
        }
        fn try_commit(&mut self) -> Result<(), StateError> {
            Ok(())
        }
    }

    #[test]
    fn ac1_put_and_delete_refusals_suppress_void_effects() {
        for deleting in [false, true] {
            let (result, _, host) = run(RejectWrite::default(), FakeHost::default(), |kernel| {
                if deleting {
                    kernel.state.delete("intent");
                } else {
                    kernel.state.put("intent", b"effect".to_vec()).unwrap();
                }
                kernel.host.request(Request::Cancel {
                    session: "s".into(),
                    stream: "p".into(),
                });
                Ok(())
            });
            let cause = if deleting { "delete" } else { "write" };
            assert!(
                matches!(result, Err(KernelError::State(StateError::Refused(ref found))) if found == cause)
            );
            assert!(host.calls.is_empty());
        }
    }

    #[derive(Default)]
    struct RejectRead(MemState);
    impl State for RejectRead {
        fn get(&mut self, key: &str) -> Option<Vec<u8>> {
            self.0.get(key)
        }
        fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
            self.0.put(key, value)
        }
        fn delete(&mut self, key: &str) {
            self.0.delete(key)
        }
    }
    impl TryState for RejectRead {
        fn try_get(&mut self, _key: &str) -> Result<Option<Vec<u8>>, StateError> {
            Err(StateError::Refused("read".into()))
        }
        fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
            self.put(key, value).map_err(|e| StateError::TooLarge(e.0))
        }
        fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
            self.delete(key);
            Ok(())
        }
        fn try_commit(&mut self) -> Result<(), StateError> {
            Ok(())
        }
    }

    #[test]
    fn ac1_failed_read_stops_before_provider_effect() {
        let (result, _, host) = run(RejectRead::default(), FakeHost::default(), |kernel| {
            let _ = kernel.state.try_get("profile")?;
            let _ = kernel.host.start_provider("{}", "hello");
            Ok(())
        });
        assert!(
            matches!(result, Err(KernelError::State(StateError::Refused(ref cause))) if cause == "read")
        );
        assert!(host.calls.is_empty());
    }
    impl State for RejectCommit {
        fn get(&mut self, key: &str) -> Option<Vec<u8>> {
            self.0.get(key)
        }
        fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
            self.0.put(key, value)
        }
        fn delete(&mut self, key: &str) {
            self.0.delete(key)
        }
    }
    impl TryState for RejectCommit {
        fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError> {
            Ok(self.get(key))
        }
        fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
            self.put(key, value).map_err(|e| StateError::TooLarge(e.0))
        }
        fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
            self.delete(key);
            Ok(())
        }
        fn try_commit(&mut self) -> Result<(), StateError> {
            Err(StateError::Refused("storage".into()))
        }
    }

    #[test]
    fn ac1_commit_refusal_fails_call_and_suppresses_timer() {
        let (result, _, host) = run(RejectCommit::default(), FakeHost::default(), |kernel| {
            kernel.state.put("intent", b"effect".to_vec()).unwrap();
            kernel.host.timer_after("deadline", 100);
            Ok(())
        });
        assert!(
            matches!(result, Err(KernelError::State(StateError::Refused(ref cause))) if cause == "storage")
        );
        assert!(host.calls.is_empty());
    }

    #[test]
    fn ac1_provider_effect_waits_for_durable_intent() {
        let (result, _, host) = run(RejectCommit::default(), FakeHost::default(), |kernel| {
            kernel.state.put("intent", b"effect".to_vec()).unwrap();
            let _ = kernel.host.start_provider("{}", "hello");
            Ok(())
        });
        assert!(matches!(
            result,
            Err(KernelError::State(StateError::Refused(_)))
        ));
        assert!(!host
            .calls
            .iter()
            .any(|call| matches!(call, crate::sessions::HostCall::StartProvider { .. })));
    }

    #[test]
    fn ac2_later_error_keeps_pre_effect_intent() {
        let (result, mut state, host) = run(MemState::new(), FakeHost::default(), |kernel| {
            kernel.state.put("intent", b"effect".to_vec()).unwrap();
            let _ = kernel.host.start_provider("{}", "hello");
            Err::<(), _>(KernelError::Backend("later".into()))
        });
        assert!(matches!(result, Err(KernelError::Backend(_))));
        assert_eq!(state.get("intent"), Some(b"effect".to_vec()));
        assert_eq!(
            host.calls
                .iter()
                .filter(|call| matches!(call, crate::sessions::HostCall::StartProvider { .. }))
                .count(),
            1
        );
    }
}
