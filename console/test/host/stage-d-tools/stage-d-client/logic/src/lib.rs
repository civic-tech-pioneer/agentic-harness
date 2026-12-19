//! Stage D fixture on the current asynchronous sessions contract.
wit_bindgen::generate!({ world: "client", path: "../wit", generate_all });

use exports::mods::stagedclient::api::Guest;
use mods::agent::sessions;

struct Client;
export!(Client);

impl Guest for Client {
    async fn tool_identity(session: String) -> Result<String, String> {
        sessions::tool_identity(session).await.map_err(|e| format!("{e:?}"))
    }
    async fn start(key: String, input: String) -> Result<String, String> {
        sessions::start(key, "Tools".into(), "{}".into(), input)
            .await
            .map_err(|e| format!("{e:?}"))
    }

    async fn drive(session: String) -> Result<(), String> {
        sessions::drive(session).await.map_err(|e| format!("{e:?}"))
    }

    async fn read(session: String) -> Result<Vec<String>, String> {
        sessions::read(session, 0, None, 200)
            .await
            .map(|page| page.entries)
            .map_err(|e| format!("{e:?}"))
    }

    async fn note(id: String) -> String {
        let identity = watane::host::caller::identity().unwrap_or_default();
        format!("preview tool result {id} ({identity})")
    }
}
