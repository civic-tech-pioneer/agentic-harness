//! Test-only skill-only offerer; the separate profile-only and dual offerers still link.
wit_bindgen::generate!({ world: "skilloffers", path: "../wit", generate_all });
use exports::mods::agent::skill_offers::{Guest as Skills, OfferedSkill, SkillFile};
use exports::mods::skilloffers::api::Guest;
use watane::host::state;
struct SkillOnly;
export!(SkillOnly);
impl Skills for SkillOnly {
    async fn skills() -> Result<Vec<OfferedSkill>, watane::host::refusal::Code> {
        let changed = state::get("skill-changed").is_ok_and(|v| v.is_some());
        let content = if changed { "---\nname: writer\ndescription: Write clearly\n---\nUse long sentences.\n" }
            else { "---\nname: writer\ndescription: Write clearly\n---\nUse short sentences.\n" };
        Ok(vec![OfferedSkill { name: "writer".into(), description: "Write clearly".into(),
            files: vec![SkillFile { path: "SKILL.md".into(), content:
                content.into() }] }])
    }
}
impl Guest for SkillOnly {
    async fn ping() {}
    async fn change() { let _ = state::put("skill-changed", b"1"); }
}
