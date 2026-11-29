//! Test-only (S170-5): AGT-J7's stand-in client: calls the kernel as this mod; `change-offer`
//! asks `local/factoryoffers` to change the implementer's offer.
wit_bindgen::generate!({ world: "factory", path: "../wit", generate_all });

use exports::mods::factory::api::Guest;
use mods::agent::sessions;

struct Factory;
export!(Factory);

impl Guest for Factory {
    fn profiles() -> Vec<String> {
        sessions::profiles().into_iter().map(|p| p.name).collect()
    }
    fn start(key: String, profile: String, input: String) -> Result<String, String> {
        sessions::start(&key, &profile, "{}", &input).map_err(|e| format!("{e:?}"))
    }
    fn say(session: String, key: String, input: String) -> Result<u64, String> {
        sessions::say(&session, &key, &input).map_err(|e| format!("{e:?}"))
    }
    fn turn(session: String) -> Result<String, String> {
        let list = sessions::list(None, 64).map_err(|e| format!("{e:?}"))?;
        list.into_iter()
            .find(|s| s.id == session)
            .map(|s| s.turn)
            .ok_or_else(|| "unlisted".into())
    }
    fn change_offer() {
        mods::factoryoffers::api::change();
    }
}
