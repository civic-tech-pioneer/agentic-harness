//! Test-only (S170-5): AGT-J7's stand-in client: calls the kernel as this mod; `change-offer`
//! asks `local/factoryoffers` to change the implementer's offer.
wit_bindgen::generate!({ world: "factory", path: "../wit", generate_all });

use exports::mods::factory::api::Guest;
use mods::agent::sessions;

struct Factory;
export!(Factory);

impl Guest for Factory {
    async fn profiles() -> Vec<String> {
        sessions::profiles()
            .await
            .into_iter()
            .map(|p| p.name)
            .collect()
    }
    async fn start(key: String, profile: String, input: String) -> Result<String, String> {
        sessions::start(key, profile, "{}".into(), input)
            .await
            .map_err(|e| format!("{e:?}"))
    }
    async fn say(session: String, key: String, input: String) -> Result<u64, String> {
        sessions::say(session, key, input)
            .await
            .map_err(|e| format!("{e:?}"))
    }
    async fn drive(session: String) -> Result<(), String> {
        sessions::drive(session).await.map_err(|e| format!("{e:?}"))
    }
    async fn cancel(session: String) {
        sessions::cancel(session).await;
    }
    async fn turn(session: String) -> Result<String, String> {
        let list = sessions::list(None, 64)
            .await
            .map_err(|e| format!("{e:?}"))?;
        list.into_iter()
            .find(|s| s.id == session)
            .map(|s| s.turn)
            .ok_or_else(|| "unlisted".into())
    }
    async fn change_offer() {
        mods::factoryoffers::api::change().await;
    }
    async fn change_skill() {
        mods::factoryoffers::api::change_skill().await;
    }
    async fn skill_ping() {
        mods::skilloffers::api::ping().await;
    }
    async fn badmode(mode: u8) {
        mods::badoffers::api::set_mode(mode).await;
    }
}
