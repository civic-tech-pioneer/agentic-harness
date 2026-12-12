//! S424-14: one awaited role-turn and direct attach pipe on either sessions provider.
wit_bindgen::generate!({ world: "client", path: "../wit", generate_all });

use exports::mods::c5client::api::{Guest, RoleAnswer, RoleError, TranscriptPage};
use mods::agent::sessions;
use std::{future::{poll_fn, Future}, task::Poll};
use watane::host::caller;
use wit_bindgen::rt::async_support::StreamReader;

struct Client;
export!(Client);

impl Guest for Client {
    async fn identity() -> String {
        caller::identity().unwrap_or_else(|_| "unknown".into())
    }

    async fn role_turn(
        key: String,
        profile: String,
        text: String,
    ) -> Result<RoleAnswer, RoleError> {
        let mut turn = Box::pin(sessions::role_turn(key, profile, text));
        let mut cancelled = Box::pin(caller::on_cancel());
        let result = poll_fn(|cx| {
            if let Poll::Ready(answer) = turn.as_mut().poll(cx) {
                return Poll::Ready(answer);
            }
            if cancelled.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Err(sessions::RoleError::Failed("cancelled: caller left".into())));
            }
            Poll::Pending
        }).await;
        drop(turn);
        result
            .map(|answer| RoleAnswer {
                session: answer.session,
                turn: answer.turn,
                answer: answer.answer,
            })
            .map_err(|error| match error {
                sessions::RoleError::NotAllowed(message) => RoleError::NotAllowed(message),
                sessions::RoleError::Refused(message) => RoleError::Refused(message),
                sessions::RoleError::Unavailable(message) => RoleError::Unavailable(message),
                sessions::RoleError::Failed(message) => RoleError::Failed(message),
                sessions::RoleError::Unreadable(message) => RoleError::Unreadable(message),
            })
    }

    async fn profiles() -> Vec<String> {
        sessions::profiles().await.into_iter().map(|p| p.name).collect()
    }

    async fn start(key: String, profile: String, overlay: String, input: String) -> Result<String, String> {
        sessions::start(key, profile, overlay, input).await.map_err(|e| format!("{e:?}"))
    }

    async fn check(profile: String, overlay: String) -> Vec<String> {
        sessions::check(profile, overlay)
            .await
            .into_iter()
            .map(|r| format!("{}: {}", r.field, r.reason))
            .collect()
    }

    async fn read(
        session: String,
        after: u64,
        before: Option<u64>,
        max: u32,
    ) -> Result<TranscriptPage, String> {
        sessions::read(session, after, before, max)
            .await
            .map(|p| TranscriptPage {
                entries: p.entries,
                last: p.last,
            })
            .map_err(|e| format!("{e:?}"))
    }

    async fn attach(session: String, after: u64, caps: String) -> StreamReader<Vec<u8>> {
        sessions::attach(session, after, caps).await.body
    }

    async fn say(session: String, key: String, input: String) -> Result<u64, String> {
        sessions::say(session, key, input).await.map_err(|e| format!("{e:?}"))
    }

    async fn drive(session: String) -> Result<(), String> {
        sessions::drive(session).await.map_err(|e| format!("{e:?}"))
    }

    async fn cancel(session: String) {
        sessions::cancel(session).await;
    }

    async fn delete(session: String) -> Result<(), String> {
        sessions::delete(session).await.map_err(|e| format!("{e:?}"))
    }

    async fn list() -> Result<Vec<String>, String> {
        sessions::list(None, 64)
            .await
            .map(|sessions| sessions.into_iter().map(|session| session.id).collect())
            .map_err(|e| format!("{e:?}"))
    }
}
