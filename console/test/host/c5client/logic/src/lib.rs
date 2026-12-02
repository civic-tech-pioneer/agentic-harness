//! S239: the same tool-less C5 caller is linked to the kernel and mock in separate previews.
wit_bindgen::generate!({ world: "client", path: "../wit", generate_all });

use exports::mods::c5client::api::{Guest, TranscriptPage};
use exports::watane::host::stream_sink;
use mods::agent::sessions;
use watane::host::{state, streams};

struct Client;
export!(Client);

impl Guest for Client {
    fn profiles() -> Vec<String> {
        sessions::profiles().into_iter().map(|p| p.name).collect()
    }
    fn check(profile: String, overlay: String) -> Vec<String> {
        sessions::check(&profile, &overlay)
            .into_iter()
            .map(|r| format!("{}: {}", r.field, r.reason))
            .collect()
    }
    fn start(key: String, profile: String, input: String) -> Result<String, String> {
        sessions::start(&key, &profile, "{}", &input).map_err(|e| format!("{e:?}"))
    }
    fn read(
        session: String,
        after: u64,
        before: Option<u64>,
        max: u32,
    ) -> Result<TranscriptPage, String> {
        sessions::read(&session, after, before, max)
            .map(|p| TranscriptPage {
                entries: p.entries,
                last: p.last,
            })
            .map_err(|e| format!("{e:?}"))
    }
    // #230: each attach starts the item list afresh, and attach-items reads only the latest
    // attach's stream, so an earlier stream's replay or `synced` never counts for this one.
    fn attach(session: String, after: u64, caps: String) -> Result<String, String> {
        state::put("attach-items", b"");
        let stream = sessions::attach(&session, after, &caps).map_err(|e| format!("{e:?}"))?;
        state::put("attach-stream", stream.as_bytes());
        Ok(stream)
    }
    fn attach_items() -> Vec<String> {
        let current = state::get("attach-stream").unwrap_or_default();
        let current = String::from_utf8_lossy(&current);
        let bytes = state::get("attach-items").unwrap_or_default();
        String::from_utf8_lossy(&bytes)
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter(|(stream, _)| *stream == current)
            .map(|(_, body)| body.to_string())
            .collect()
    }
    fn delete(session: String) -> Result<(), String> {
        sessions::delete(&session).map_err(|e| format!("{e:?}"))
    }
    fn list() -> Result<Vec<String>, String> {
        sessions::list(None, 64)
            .map(|s| s.into_iter().map(|i| i.id).collect())
            .map_err(|e| format!("{e:?}"))
    }
}

// A sessions.attach stream belongs to this caller. The real host requires the
// consumer to export stream-sink before it will let the provider open one.
impl stream_sink::Guest for Client {
    fn items(stream: String, items: Vec<streams::Item>) -> streams::SinkOutcome {
        let mut bytes = state::get("attach-items").unwrap_or_default();
        for item in items {
            bytes.extend_from_slice(stream.as_bytes());
            bytes.push(b'\t');
            bytes.extend_from_slice(&item.body);
            bytes.push(b'\n');
        }
        state::put("attach-items", &bytes);
        streams::SinkOutcome::Taken
    }
    fn ended(_stream: String, _outcome: streams::Outcome) {}
}
