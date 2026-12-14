//! F1.2: a provider that reports failure but never acknowledges interrupt.
wit_bindgen::generate!({ path: "wit", world: "claude-code", generate_all });

use exports::mods::claude_code::sessions::{Guest, Started};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use watane::host::claude_types::{Decision, SessionError, StartError};
use wit_bindgen::rt::async_support::{spawn_local, StreamReader};

struct Mod;
static INTERRUPT_STARTED: AtomicBool = AtomicBool::new(false);
static INTERRUPT_DROPPED: AtomicBool = AtomicBool::new(false);
static HOLD: AtomicBool = AtomicBool::new(false);
static HOLD_READY: AtomicBool = AtomicBool::new(false);
static INTERRUPT_COUNT: AtomicUsize = AtomicUsize::new(0);
static STOP_INTERRUPT_DROPPED: AtomicBool = AtomicBool::new(false);

struct InterruptGuard(usize);
impl Drop for InterruptGuard {
    fn drop(&mut self) {
        INTERRUPT_DROPPED.store(true, Ordering::SeqCst);
        if self.0 == 2 {
            STOP_INTERRUPT_DROPPED.store(true, Ordering::SeqCst);
        }
    }
}

impl Guest for Mod {
    async fn start(
        _request: String,
        _launch: String,
        input: String,
    ) -> Result<Started, StartError> {
        HOLD.store(input.contains("hold-interrupt"), Ordering::SeqCst);
        Ok(Started {
            session: "stalled".into(),
            direct: true,
        })
    }

    async fn consent(_request: String) -> Option<String> {
        None
    }

    async fn events(_session: String) -> StreamReader<Vec<u8>> {
        let (mut writer, reader) = wit_stream::new();
        drop(spawn_local(async move {
            if HOLD.load(Ordering::SeqCst) {
                let _ = writer.write_one(br#"{"type":"system","subtype":"init","session_id":"5b1f0a52-3c1e-4c53-9d0e-7a1d3f6c2b12"}"#.to_vec()).await;
                HOLD_READY.store(true, Ordering::SeqCst);
                std::future::pending::<()>().await;
            } else {
                let _ = writer
                    .write_one(br#"{"type":"error","code":"forced"}"#.to_vec())
                    .await;
            }
        }));
        reader
    }

    async fn say(_session: String, _content: String) -> Result<(), SessionError> {
        Ok(())
    }
    async fn answer(_session: String, _ask: String, _d: Decision) -> Result<(), SessionError> {
        Ok(())
    }
    async fn interrupt(_session: String) -> Result<(), SessionError> {
        let ordinal = INTERRUPT_COUNT.fetch_add(1, Ordering::SeqCst) + 1;
        INTERRUPT_STARTED.store(true, Ordering::SeqCst);
        let _guard = InterruptGuard(ordinal);
        std::future::pending().await
    }
    // Test probe: success means the pending interrupt was started and survives.
    async fn compact(session: String) -> Result<(), SessionError> {
        if session == "hold-ready" {
            return HOLD_READY
                .load(Ordering::SeqCst)
                .then_some(())
                .ok_or(SessionError::NotYours);
        }
        if session == "stop-interrupt-pending" {
            return (INTERRUPT_COUNT.load(Ordering::SeqCst) >= 2
                && !STOP_INTERRUPT_DROPPED.load(Ordering::SeqCst))
            .then_some(())
            .ok_or(SessionError::NotYours);
        }
        if INTERRUPT_STARTED.load(Ordering::SeqCst) && !INTERRUPT_DROPPED.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(SessionError::NotYours)
        }
    }
}

export!(Mod);
