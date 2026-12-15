//! Test-only intermittent offering mod: the host skips its refusal in a collect.
wit_bindgen::generate!({ world: "badoffers", path: "../wit", generate_all });

use exports::mods::agent::offers::{Guest as Offers, OfferedProfile};
use exports::mods::badoffers::api::Guest;
use watane::host::{refusal, state};

struct Bad;
export!(Bad);

impl Offers for Bad {
    async fn profiles() -> Result<Vec<OfferedProfile>, refusal::Code> {
        let mode = state::get("mode")
            .ok()
            .flatten()
            .and_then(|v| v.first().copied())
            .unwrap_or(0);
        if mode == 0 {
            return Err(refusal::Code::Internal);
        }
        Ok(vec![OfferedProfile {
            name: "flaky".into(),
            description: "Intermittent offer".into(),
            profile: r#"{"backend":"claude","tools":["Read"]}"#.into(),
        }])
    }
}

impl Guest for Bad {
    async fn set_mode(mode: u8) {
        let _ = state::put("mode", &[mode]);
    }
}
