//! Test-only (S170-5): the offers of AGT-J7's stand-in factory, "implementer" and "reviewer"
//! (TECHNICAL case 86); `change` switches the implementer's text. No `Bash` or `sandbox`: the
//! preview's provider holds the `claude-code` grant only, and the stand-in proves the consent path, not the
//! factory's shell start (TECHNICAL 17, "AGT-J7 on the fakes").
wit_bindgen::generate!({ world: "factoryoffers", path: "../wit", generate_all });

use exports::mods::agent::offers::{Guest as Offers, OfferedProfile};
use exports::mods::agent::skill_offers::{Guest as SkillOffers, OfferedSkill, SkillFile};
use exports::mods::factoryoffers::api::Guest;
use watane::host::state;

const IMPLEMENTER: &str = r#"{"backend":"claude","tools":["Read","Edit"]}"#;
const IMPLEMENTER_2: &str = r#"{"backend":"claude","tools":["Read","Edit","Grep"]}"#;
const REVIEWER: &str = r#"{"backend":"openai","model":"gpt-5"}"#;

struct Factory;
export!(Factory);

impl Offers for Factory {
    async fn profiles() -> Result<Vec<OfferedProfile>, watane::host::refusal::Code> {
        let changed = state::get("changed").is_ok_and(|v| v.is_some());
        Ok(vec![
            OfferedProfile {
                name: "implementer".into(),
                description: "Claude with file tools (read and edit)".into(),
                profile: (if changed { IMPLEMENTER_2 } else { IMPLEMENTER }).into(),
            },
            OfferedProfile {
                name: "reviewer".into(),
                description: "ChatGPT, no tools".into(),
                profile: REVIEWER.into(),
            },
        ])
    }
}

impl Guest for Factory {
    async fn change() {
        let _ = state::put("changed", b"1");
    }
    async fn change_skill() {
        let _ = state::put("skill-changed", b"1");
    }
}

impl SkillOffers for Factory {
    async fn skills() -> Result<Vec<OfferedSkill>, watane::host::refusal::Code> {
        let changed = state::get("skill-changed").is_ok_and(|v| v.is_some());
        let content = if changed {
            "---\nname: research\ndescription: Find sources\n---\nChanged skill content.\n"
        } else {
            "---\nname: research\ndescription: Find sources\n---\nOriginal skill content.\n"
        };
        Ok(vec![OfferedSkill { name: "research".into(), description: "Find sources".into(),
            files: vec![SkillFile { path: "SKILL.md".into(), content: content.into() }] }])
    }
}
