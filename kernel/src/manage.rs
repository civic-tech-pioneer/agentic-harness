//! Participant-controlled profile manager (TECHNICAL 9.10).
//! The host's answered access stream, never the requesting page, is the write authority.

use crate::access::{self, AccessEntry, OfferLink, ProfileIndexEntry};
use crate::error::{KernelError, Refusal};
use crate::profile::{grammar_problems, parse_profile};
use crate::sessions::{Host, Kernel};
use crate::state::State;
use serde::{
    de::{MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessError {
    NotPage,
    NoMod,
    TooLarge,
    TooMany,
}
impl AccessError {
    pub fn code(self) -> &'static str {
        match self {
            Self::NotPage => "not-page",
            Self::NoMod => "no-mod",
            Self::TooLarge => "too-large",
            Self::TooMany => "too-many",
        }
    }
}

/// Native fake of the exact four TECHNICAL 15 question variants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessQuestion {
    Manage,
    Allow {
        client: String,
        profile: String,
        reach: String,
    },
    Store {
        profile: String,
        text: String,
    },
    Remove {
        profile: String,
    },
    SkillStore {
        name: String,
        text: String,
    },
    SkillRemove {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedProfile {
    pub name: String,
    pub description: String,
    pub profile: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Current,
    Changed,
    Stale,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProfile {
    pub name: String,
    pub digest: String,
    pub rev: u32,
    pub bytes: u32,
    pub offer: Option<String>,
    pub stale: bool,
    pub gone: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub profile: String,
    pub digest: String,
    pub standing: Standing,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    pub identity: String,
    pub allowed: Vec<Allowed>,
    pub asking: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BoundStream {
    pub(crate) stream: String,
    pub(crate) connection: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(crate) enum Pending {
    Allow {
        client: String,
        profile: String,
        digest: String,
        rev: u32,
        #[serde(default)]
        skills: Vec<access::SkillPin>,
    },
    Store {
        profile: String,
        digest: String,
        base: Option<String>,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offer: Option<OfferLink>,
    },
    Remove {
        profile: String,
        base: String,
    },
    SkillAdopt {
        name: String,
        offer: crate::skill_offers::OfferedSkill,
        digest: String,
        base: Option<String>,
        connection: String,
        lease_stream: String,
        text: String,
    },
    SkillDelete {
        name: String,
        base: String,
        connection: String,
        lease_stream: String,
    },
}

pub(crate) fn refusal(field: &str, reason: &str) -> KernelError {
    KernelError::Refused(vec![Refusal {
        field: field.into(),
        backend: String::new(),
        model: String::new(),
        reason: reason.into(),
    }])
}

pub(crate) fn read<T: for<'de> Deserialize<'de>>(state: &mut impl State, key: &str) -> Option<T> {
    state.get(key).and_then(|b| serde_json::from_slice(&b).ok())
}
pub(crate) fn put<T: Serialize>(state: &mut impl State, key: &str, value: &T) {
    let _ = state.put(
        key,
        serde_json::to_vec(value).expect("manager state serializes"),
    );
}
fn pending(state: &mut impl State) -> Vec<String> {
    read(state, "access-asks").unwrap_or_default()
}
pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
pub(crate) fn valid_profile_text(text: &str) -> bool {
    if text.len() > 1_048_576 || serde_json::from_str::<Strict>(text).is_err() {
        return false;
    }
    let (profile, problems) = parse_profile(text);
    problems.is_empty()
        && grammar_problems(&profile).is_empty()
        && profile.skills.iter().all(|s| s.adopted.is_none())
}
/// Parse once while refusing duplicate keys at every depth. A duplicate cannot change what the
/// manager says the participant allowed when a later parser picks a different occurrence.
struct Strict(Value);
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Strict;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("JSON")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Strict, E> {
                Ok(Strict(Value::Bool(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Strict, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| Strict(Value::Number(n)))
                    .ok_or_else(|| E::custom("non-finite number"))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Strict, E> {
                Ok(Strict(Value::String(v.into())))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Strict, E> {
                Ok(Strict(Value::String(v)))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Strict, A::Error> {
                let mut out = Vec::new();
                while let Some(v) = seq.next_element::<Strict>()? {
                    out.push(v.0);
                }
                Ok(Strict(Value::Array(out)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Strict, A::Error> {
                let mut out = serde_json::Map::new();
                let mut seen = HashSet::new();
                while let Some((key, value)) = map.next_entry::<String, Strict>()? {
                    if !seen.insert(key.clone()) {
                        return Err(serde::de::Error::custom("duplicate key"));
                    }
                    out.insert(key, value.0);
                }
                Ok(Strict(Value::Object(out)))
            }
        }
        deserializer.deserialize_any(V)
    }
}

const FIELDS: &[&str] = &[
    "backend",
    "model",
    "fallback-models",
    "effort",
    "system-prompt",
    "tools",
    "toolsets",
    "delegates",
    "allow",
    "deny",
    "mode",
    "ask",
    "pre-tool-check",
    "subagents",
    "subagent-depth",
    "subagent-limits",
    "skills",
    "sandbox",
    "json-schema",
    "max-turns",
    "max-tool-errors",
    "max-tokens",
    "max-budget-usd",
    "ask-expiry",
    "persist",
    "partial",
];
fn default_field(name: &str) -> Value {
    match name {
        "backend" => Value::String("claude".into()),
        "mode" => Value::String("manual".into()),
        "ask" | "partial" => Value::Bool(false),
        "persist" => Value::Bool(true),
        "subagent-depth" => Value::Number(1.into()),
        "fallback-models" | "tools" | "toolsets" | "delegates" | "allow" | "deny" | "subagents"
        | "skills" => Value::Array(Vec::new()),
        _ => Value::Null,
    }
}
pub(crate) fn field_digests(text: &str) -> Option<BTreeMap<String, String>> {
    let Strict(Value::Object(map)) = serde_json::from_str::<Strict>(text).ok()? else {
        return None;
    };
    Some(
        FIELDS
            .iter()
            .map(|name| {
                let value = map
                    .get(*name)
                    .cloned()
                    .unwrap_or_else(|| default_field(name));
                (
                    name.to_string(),
                    access::digest(
                        &serde_json_canonicalizer::to_vec(&value)
                            .expect("JSON value canonicalizes"),
                    ),
                )
            })
            .collect(),
    )
}
pub(crate) fn changed_fields(
    old: Option<&BTreeMap<String, String>>,
    new: &BTreeMap<String, String>,
) -> Vec<String> {
    FIELDS
        .iter()
        .filter(|name| old.is_none_or(|m| m.get(**name) != new.get(**name)))
        .map(|name| name.to_string())
        .collect()
}
fn code(connection: &str) -> String {
    const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let hash = Sha256::digest(connection.as_bytes());
    let mut acc = 0u32;
    let mut bits = 0u32;
    let mut out = String::new();
    for byte in hash {
        acc = (acc << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32[((acc >> bits) & 31) as usize] as char);
            if out.len() == 6 {
                return out;
            }
        }
    }
    out
}
fn shown(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if (' '..='~').contains(&c) {
                c.to_string()
            } else {
                format!("\\u{{{:04X}}}", c as u32)
            }
        })
        .collect()
}
pub(crate) fn reach(text: &str, client: Option<&str>) -> Result<String, KernelError> {
    let (p, problems) = parse_profile(text);
    if !problems.is_empty() {
        return Err(refusal("profile", "invalid profile"));
    }
    let mut lines = Vec::new();
    let backend = p.backend.as_deref().unwrap_or("claude");
    let model = p
        .model
        .as_deref()
        .map(shown)
        .unwrap_or_else(|| "its default model".into());
    lines.push(match backend {
        "openai" => format!("ChatGPT, model {model}"),
        _ => {
            if p.model.is_some() {
                format!("Claude Code, model {model}")
            } else {
                "Claude Code, its default model".into()
            }
        }
    });
    if backend == "claude" {
        if p.tools.iter().any(|t| {
            ["Read", "Write", "Edit", "Glob", "Grep", "NotebookEdit"].contains(&t.as_str())
        }) {
            lines.push("Can read and change files in the folders you choose".into());
        }
        if let Some(first) = crate::refuse::sandbox_problems(&p).first() {
            return Err(refusal(
                "profile",
                &format!("{}: {}", first.field, first.reason),
            ));
        }
        if crate::refuse::is_shell(&p) {
            lines.push("Can run programs and use the web, inside Claude's sandbox".into());
            let mut domains: Vec<String> = crate::refuse::sandbox_domains(&p)
                .iter()
                .map(|d| shown(d))
                .collect();
            domains.sort();
            lines.push(if domains.is_empty() {
                "Programs and web fetches have no network".into()
            } else {
                format!(
                    "Programs and web fetches may reach only: {}",
                    domains.join(", ")
                )
            });
            if p.tools.iter().any(|t| t == "WebSearch") {
                lines.push(
                    "Web search runs on Anthropic's servers and reaches nothing from this computer"
                        .into(),
                );
            }
        }
        if p.tools.is_empty() {
            lines.push("No built-in tools".into());
        }
    }
    let list = |name: &str, values: &[String]| {
        let mut values: Vec<String> = values.iter().map(|s| shown(s)).collect();
        values.sort();
        (!values.is_empty()).then(|| format!("{name}: {}", values.join(", ")))
    };
    if let Some(line) = list("Tools", &p.tools) {
        lines.push(line);
    }
    if let Some(line) = list("Without asking", &p.allow) {
        lines.push(line);
    }
    lines.push(if p.ask == Some(true) {
        match client {
            Some("page") => "Asks you, in the agent console, before each other tool call".into(),
            Some(c) => format!(
                "Asks {} before each other tool call; {} may allow any of them",
                shown(c),
                shown(c)
            ),
            None => "Asks the mod that starts it before each other tool call".into(),
        }
    } else {
        "Refuses each tool call no rule allows".into()
    });
    if let Some(mode) = p.mode.as_deref().filter(|m| *m != "manual") {
        let meaning = match mode {
            "accept-edits" => "file edits run without asking",
            "plan" => "plans only, changes nothing",
            "dont-ask" => "refuses what no rule allows, asks nobody",
            _ => "",
        };
        lines.push(format!("Mode: {}, {meaning}", shown(mode)));
    }
    if let Some(line) = list("Toolsets", &p.toolsets) {
        lines.push(line);
    }
    if let Some(line) = list(
        "Skills",
        &p.skills
            .iter()
            .map(|s| s.adopted.clone().unwrap_or_else(|| s.name.clone()))
            .collect::<Vec<_>>(),
    ) {
        lines.push(line);
    }
    if let Some(line) = list("Delegates", &p.delegates) {
        lines.push(format!("{line} (each narrower than this profile)"));
    }
    let mut limits = Vec::new();
    if let Some(v) = p.max_turns {
        limits.push(format!("max-turns {v}"));
    }
    if let Some(v) = p.max_tool_errors {
        limits.push(format!("max-tool-errors {v}"));
    }
    if let Some(v) = p.max_tokens {
        limits.push(format!("max-tokens {v}"));
    }
    if let Some(v) = p.max_budget_usd {
        limits.push(format!("max-budget-usd {v}"));
    }
    if let Some(v) = p.ask_expiry {
        limits.push(format!("ask-expiry {v}"));
    }
    if let Some(v) = p.subagent_depth {
        limits.push(format!("subagent-depth {v}"));
    }
    if let Some(v) = p.subagent_limits {
        limits.push(format!("subagent-limits {}", shown(&v.to_string())));
    }
    if !limits.is_empty() {
        lines.push(format!("Limits: {}", limits.join(", ")));
    }
    let text = lines.join("\n");
    if text.len() > 4096 {
        return Err(refusal("profile", "too wide to show"));
    }
    Ok(text)
}

impl<S: State, H: Host> Kernel<S, H> {
    pub(crate) fn cleanup_access_after_restart(&mut self) {
        if let Some(streams) = read::<Vec<String>>(&mut self.state, "access-asks") {
            for stream in streams {
                self.state.delete(&format!("access-ask/{stream}"));
                self.state.delete(&format!("stream/{stream}"));
            }
            self.state.delete("access-asks");
        }
        for key in ["manage-ask", "manage-lease"] {
            if let Some(bound) = read::<BoundStream>(&mut self.state, key) {
                self.state.delete(&format!("stream/{}", bound.stream));
                self.state.delete(key);
            }
        }
    }
    fn connection_for(&mut self, caller: &str) -> Result<String, KernelError> {
        if caller != "page" {
            return Err(KernelError::NotOwner);
        }
        self.host.connection().ok_or(KernelError::NotOwner)
    }
    pub(crate) fn lease(&mut self, caller: &str) -> Result<BoundStream, KernelError> {
        let connection = self.connection_for(caller)?;
        self.begin()?;
        let lease: BoundStream =
            read(&mut self.state, "manage-lease").ok_or(KernelError::NotOwner)?;
        if lease.connection != connection {
            return Err(KernelError::NotOwner);
        }
        Ok(lease)
    }
    pub(crate) fn question(
        &mut self,
        q: AccessQuestion,
        data: Pending,
    ) -> Result<String, KernelError> {
        let mut ids = pending(&mut self.state);
        if ids.len() >= 4 {
            return Err(KernelError::Busy("4 access questions".into()));
        }
        let stream = self
            .host
            .access_ask(q)
            .map_err(|e| KernelError::Backend(e.code().into()))?;
        put(&mut self.state, &format!("access-ask/{stream}"), &data);
        put(
            &mut self.state,
            &format!("stream/{stream}"),
            &serde_json::json!({"kind":"access"}),
        );
        ids.push(stream.clone());
        put(&mut self.state, "access-asks", &ids);
        Ok(stream)
    }
    pub(crate) fn cancel_question(&mut self, stream: &str) {
        self.host.cancel_stream(stream);
        self.state.delete(&format!("access-ask/{stream}"));
        self.state.delete(&format!("stream/{stream}"));
        let mut ids = pending(&mut self.state);
        ids.retain(|id| id != stream);
        put(&mut self.state, "access-asks", &ids);
    }
    fn names_profile(&mut self, profile: &str, except: Option<&str>) -> Vec<String> {
        let mut clients: Vec<String> = read(&mut self.state, "clients").unwrap_or_default();
        clients.push("page".into());
        let mut named: Vec<String> = clients
            .iter()
            .filter(|client| {
                access::entries(&mut self.state, client)
                    .is_some_and(|entries| entries.iter().any(|e| e.profile == profile))
            })
            .cloned()
            .collect();
        for id in pending(&mut self.state)
            .into_iter()
            .filter(|id| Some(id.as_str()) != except)
        {
            match read::<Pending>(&mut self.state, &format!("access-ask/{id}")) {
                Some(Pending::Allow {
                    client, profile: p, ..
                }) if p == profile => named.push(client),
                Some(Pending::Store { profile: p, .. } | Pending::Remove { profile: p, .. })
                    if p == profile =>
                {
                    named.push("open question".into())
                }
                _ => {}
            }
        }
        match crate::withdraw::withdrawing_clients(&mut self.state, profile) {
            Some(withdrawing) => named.extend(withdrawing),
            None => named.extend(clients),
        }
        named.sort();
        named.dedup();
        named
    }
    pub fn manage_open(&mut self, caller: &str) -> Result<String, KernelError> {
        let connection = self.connection_for(caller)?;
        self.begin()?;
        let existing: Option<BoundStream> = read(&mut self.state, "manage-ask");
        if existing
            .as_ref()
            .is_some_and(|a| a.connection == connection)
        {
            return Ok(code(&connection));
        }
        let stream = self
            .host
            .access_ask(AccessQuestion::Manage)
            .map_err(|e| KernelError::Backend(e.code().into()))?;
        if let Some(old) = existing {
            self.host.cancel_stream(&old.stream);
            self.state.delete(&format!("stream/{}", old.stream));
        }
        let pairing = code(&connection);
        put(
            &mut self.state,
            "manage-ask",
            &BoundStream {
                stream: stream.clone(),
                connection,
            },
        );
        put(
            &mut self.state,
            &format!("stream/{stream}"),
            &serde_json::json!({"kind":"access"}),
        );
        Ok(pairing)
    }
    pub fn manage_close(&mut self, caller: &str) -> Result<(), KernelError> {
        let lease = self.lease(caller)?;
        self.host.cancel_stream(&lease.stream);
        self.state.delete("manage-lease");
        self.state.delete(&format!("stream/{}", lease.stream));
        Ok(())
    }
    pub fn manage_profiles(
        &mut self,
        caller: &str,
        after: Option<&str>,
        max: u32,
    ) -> Result<Vec<StoredProfile>, KernelError> {
        self.lease(caller)?;
        if max == 0 {
            return Err(refusal("max", "must be positive"));
        }
        let index = access::index(&mut self.state);
        let start = after
            .and_then(|name| index.iter().position(|p| p.name == name))
            .map_or(0, |i| i + 1);
        Ok(index
            .into_iter()
            .skip(start)
            .take(max.min(64) as usize)
            .map(|p| StoredProfile {
                name: p.name,
                digest: p.digest,
                rev: p.rev,
                bytes: p.bytes,
                offer: p.offer.map(|o| o.name),
                stale: p.stale,
                gone: p.gone,
            })
            .collect())
    }
    pub fn manage_profile(&mut self, caller: &str, name: &str) -> Result<String, KernelError> {
        self.lease(caller)?;
        if !access::index(&mut self.state)
            .iter()
            .any(|p| p.name == name)
        {
            return Err(refusal("profile", "no such profile"));
        }
        self.state
            .get(&format!("profile/{name}"))
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(|| refusal("profile", "no such profile"))
    }
    pub fn manage_put_profile(
        &mut self,
        caller: &str,
        name: &str,
        profile: &str,
    ) -> Result<String, KernelError> {
        self.lease(caller)?;
        if !valid_name(name) {
            return Err(refusal("name", "invalid profile name"));
        }
        if profile.len() > 1_048_576 {
            return Err(KernelError::TooLarge(1_048_576));
        }
        let _: Strict = serde_json::from_str(profile)
            .map_err(|_| refusal("profile", "invalid or duplicate JSON key"))?;
        let (parsed, problems) = parse_profile(profile);
        let resolved = crate::skill_offers::resolve_json(&mut self.state, profile)?;
        let checked = parse_profile(&resolved).0;
        if !grammar_problems(&checked).is_empty() {
            return Err(refusal("skills", "invalid adopted skill"));
        }
        if !problems.is_empty() || !grammar_problems(&parsed).is_empty() {
            return Err(refusal("profile", "invalid profile"));
        }
        let index = access::index_checked(&mut self.state)
            .ok_or_else(|| refusal("profile", "unreadable profile index"))?;
        let old = index.iter().find(|p| p.name == name);
        if old.is_none() && index.len() >= 256 {
            return Err(refusal("name", "256 profiles"));
        }
        if old.is_some_and(|p| p.rev == u32::MAX) {
            return Err(refusal("profile", "version limit reached"));
        }
        let digest = access::digest(profile.as_bytes());
        if old.is_some_and(|p| p.digest == digest) {
            return Ok(digest);
        }
        let next_fields =
            field_digests(profile).ok_or_else(|| refusal("profile", "invalid profile"))?;
        let previous = old
            .and_then(|_| self.state.get(&format!("profile/{name}")))
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|s| field_digests(&s));
        let changed = changed_fields(previous.as_ref(), &next_fields);
        let mut text = reach(profile, None)?;
        if old.is_some() {
            if !changed.is_empty() {
                text.push_str(&format!("\nChanged: {}", changed.join(", ")));
            }
        } else {
            text.push_str("\nNew profile");
        }
        if text.len() > 4096 {
            return Err(refusal("profile", "too wide to show"));
        }
        self.question(
            AccessQuestion::Store {
                profile: name.into(),
                text,
            },
            Pending::Store {
                profile: name.into(),
                digest: digest.clone(),
                base: old.map(|p| p.digest.clone()),
                text: profile.into(),
                offer: None,
            },
        )?;
        Ok(digest)
    }
    pub fn manage_delete_profile(&mut self, caller: &str, name: &str) -> Result<(), KernelError> {
        self.lease(caller)?;
        let index = access::index_checked(&mut self.state)
            .ok_or_else(|| refusal("profile", "unreadable profile index"))?;
        let row = index
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| refusal("profile", "no such profile"))?;
        let base = row.digest.clone();
        let named = self.names_profile(name, None);
        if !named.is_empty() {
            return Err(refusal(
                "profile",
                &format!("allowed for {}", named.join(", ")),
            ));
        }
        self.question(
            AccessQuestion::Remove {
                profile: name.into(),
            },
            Pending::Remove {
                profile: name.into(),
                base,
            },
        )
        .map(|_| ())
    }
    pub fn manage_clients(
        &mut self,
        caller: &str,
        after: Option<&str>,
        max: u32,
    ) -> Result<Vec<ClientInfo>, KernelError> {
        self.lease(caller)?;
        if max == 0 {
            return Err(refusal("max", "must be positive"));
        }
        let mut clients = vec!["page".to_string()];
        clients.extend(read::<Vec<String>>(&mut self.state, "clients").unwrap_or_default());
        let start = after
            .and_then(|name| clients.iter().position(|c| c == name))
            .map_or(0, |i| i + 1);
        let index = access::index(&mut self.state);
        let ids = pending(&mut self.state);
        let mut out = Vec::new();
        for client in clients.into_iter().skip(start).take(max.min(16) as usize) {
            let allowed = access::entries(&mut self.state, &client)
                .unwrap_or_default()
                .into_iter()
                .map(|entry| {
                    let standing = match index.iter().find(|p| p.name == entry.profile) {
                        Some(p) if p.stale => Standing::Stale,
                        _ if entry.skills.iter().any(|pin| {
                            crate::skill_offers::index(&mut self.state).is_none_or(|rows| {
                                rows.iter()
                                    .find(|r| r.name == pin.name)
                                    .is_none_or(|r| r.stale || r.gone)
                            })
                        }) =>
                        {
                            Standing::Stale
                        }
                        _ if access::holds(&entry, &index)
                            && self
                                .state
                                .get(&format!("profile/{}", entry.profile))
                                .and_then(|b| String::from_utf8(b).ok())
                                .and_then(|raw| access::skill_pins(&mut self.state, &raw))
                                .as_ref()
                                == Some(&entry.skills) =>
                        {
                            Standing::Current
                        }
                        _ => Standing::Changed,
                    };
                    Allowed {
                        profile: entry.profile,
                        digest: entry.digest,
                        standing,
                    }
                })
                .collect();
            let asking = ids
                .iter()
                .filter(|id| {
                    read::<Pending>(&mut self.state, &format!("access-ask/{id}")).is_some_and(
                        |q| matches!(q, Pending::Allow { client: c, .. } if c == client),
                    )
                })
                .cloned()
                .collect();
            out.push(ClientInfo {
                identity: client,
                allowed,
                asking,
            });
        }
        Ok(out)
    }
    pub fn manage_forget(&mut self, caller: &str, client: &str) -> Result<(), KernelError> {
        self.lease(caller)?;
        let mut clients: Vec<String> = read(&mut self.state, "clients").unwrap_or_default();
        if !clients.contains(&client.to_string()) {
            return Err(refusal("client", "not a client of the kernel"));
        }
        let asked = pending(&mut self.state).into_iter().any(|id| {
            read::<Pending>(&mut self.state, &format!("access-ask/{id}"))
                .is_some_and(|q| matches!(q, Pending::Allow { client: c, .. } if c == client))
        });
        let withdrawing = crate::withdraw::has_client_withdrawing(&mut self.state, client);
        if !access::entries(&mut self.state, client)
            .unwrap_or_default()
            .is_empty()
            || asked
            || withdrawing
        {
            return Err(refusal("client", "has access or a question"));
        }
        clients.retain(|c| c != client);
        put(&mut self.state, "clients", &clients);
        Ok(())
    }
    pub fn manage_allow(
        &mut self,
        caller: &str,
        client: &str,
        profile: &str,
    ) -> Result<(), KernelError> {
        self.lease(caller)?;
        let clients: Vec<String> = read(&mut self.state, "clients").unwrap_or_default();
        if client != "page" && !clients.contains(&client.to_string()) {
            return Err(refusal("client", "not a client of the kernel"));
        }
        let index = access::index_checked(&mut self.state)
            .ok_or_else(|| refusal("profile", "unreadable profile index"))?;
        let row = index
            .iter()
            .find(|p| p.name == profile)
            .ok_or_else(|| refusal("profile", "no such profile"))?;
        if row.stale {
            return Err(refusal("profile", "its offer changed"));
        }
        let digest = row.digest.clone();
        let rev = row.rev;
        let raw_profile = self
            .state
            .get(&format!("profile/{profile}"))
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(|| refusal("profile", "unreadable profile"))?;
        if access::digest(raw_profile.as_bytes()) != digest {
            return Err(refusal("profile", "unreadable profile"));
        }
        let skills = access::skill_pins(&mut self.state, &raw_profile)
            .ok_or_else(|| refusal("skills", "missing, stale, gone or unreadable adoption"))?;
        let entries = access::entries(&mut self.state, client).unwrap_or_default();
        if entries
            .iter()
            .any(|e| e.profile == profile && access::holds(e, &index) && e.skills == skills)
        {
            return Ok(());
        }
        let ids = pending(&mut self.state);
        let questions: Vec<_> = ids
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    read::<Pending>(&mut self.state, &format!("access-ask/{id}")),
                )
            })
            .collect();
        let old: Vec<_> = questions
            .iter()
            .filter_map(|(id, q)| match q {
                Some(Pending::Allow {
                    client: c,
                    profile: p,
                    ..
                }) if c == client && p == profile => Some(id.clone()),
                _ => None,
            })
            .collect();
        if questions.iter().any(|(_, q)| matches!(q, Some(Pending::Allow { client: c, profile: p, digest: d, rev: r, skills: ps }) if c == client && p == profile && d == &digest && *r == rev && ps == &skills)) { return Ok(()); }
        if ids.len() - old.len() >= 4 {
            return Err(KernelError::Busy("4 access questions".into()));
        }
        let reserved = questions
            .iter()
            .filter(|(_, q)| {
                matches!(q, Some(Pending::Allow { client: c, profile: p, .. })
                if c == client && !entries.iter().any(|e| e.profile == *p) && p != profile)
            })
            .count();
        if !entries.iter().any(|e| e.profile == profile) && entries.len() + reserved >= 64 {
            return Err(refusal("client", "64 profiles"));
        }
        let text = self
            .state
            .get(&format!("profile/{profile}"))
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(|| refusal("profile", "no such profile"))?;
        let mut reach = reach(&text, Some(client))?;
        for pin in &skills {
            reach.push_str(&format!("\nSkill: {} {}", pin.name, pin.digest));
        }
        if entries.iter().any(|e| e.profile == profile) {
            let old_fields: Option<BTreeMap<String, String>> = read(
                &mut self.state,
                &format!("access-fields/{client}/{profile}"),
            );
            let new_fields =
                field_digests(&text).ok_or_else(|| refusal("profile", "invalid profile"))?;
            let changed = changed_fields(old_fields.as_ref(), &new_fields);
            if !changed.is_empty() {
                reach.push_str(&format!(
                    "\nChanged since the version {} has: {}",
                    shown(client),
                    changed.join(", ")
                ));
            }
            if entries
                .iter()
                .find(|e| e.profile == profile)
                .is_some_and(|e| e.skills != skills)
            {
                reach.push_str("\nChanged: skills");
            }
        }
        if reach.len() > 4096 {
            return Err(refusal("profile", "too wide to show"));
        }
        let stream = self
            .host
            .access_ask(AccessQuestion::Allow {
                client: client.into(),
                profile: profile.into(),
                reach,
            })
            .map_err(|e| KernelError::Backend(e.code().into()))?;
        for id in &old {
            self.host.cancel_stream(id);
            self.state.delete(&format!("access-ask/{id}"));
            self.state.delete(&format!("stream/{id}"));
        }
        put(
            &mut self.state,
            &format!("access-ask/{stream}"),
            &Pending::Allow {
                client: client.into(),
                profile: profile.into(),
                digest,
                rev,
                skills,
            },
        );
        put(
            &mut self.state,
            &format!("stream/{stream}"),
            &serde_json::json!({"kind":"access"}),
        );
        let mut ids = ids;
        ids.retain(|id| !old.contains(id));
        ids.push(stream);
        put(&mut self.state, "access-asks", &ids);
        Ok(())
    }
    pub fn manage_on_item(&mut self, stream: &str, item: &Value) {
        if read::<Value>(&mut self.state, &format!("stream/{stream}"))
            .as_ref()
            .and_then(|v| v.get("kind"))
            .and_then(Value::as_str)
            != Some("access")
        {
            return;
        }
        if item != &serde_json::json!({"type":"granted"}) {
            return;
        }
        if let Some(ask) = read::<BoundStream>(&mut self.state, "manage-ask") {
            if ask.stream == stream {
                if let Some(old) = read::<BoundStream>(&mut self.state, "manage-lease") {
                    self.host.cancel_stream(&old.stream);
                    self.state.delete(&format!("stream/{}", old.stream));
                }
                self.state.delete("manage-ask");
                put(&mut self.state, "manage-lease", &ask);
                return;
            }
        }
        let Some(question) = read::<Pending>(&mut self.state, &format!("access-ask/{stream}"))
        else {
            return;
        };
        if matches!(
            question,
            Pending::SkillAdopt { .. } | Pending::SkillDelete { .. }
        ) {
            self.skill_on_item(question);
            self.state.delete(&format!("access-ask/{stream}"));
            return;
        }
        match question {
            Pending::SkillAdopt { .. } | Pending::SkillDelete { .. } => unreachable!(),
            Pending::Store {
                profile,
                digest,
                base,
                text,
                offer,
            } => {
                if crate::skill_offers::resolve_json(&mut self.state, &text).is_err() {
                    return;
                }
                let Some(mut index) = access::index_checked(&mut self.state) else {
                    return;
                };
                let old = index.iter().position(|p| p.name == profile);
                if old.as_ref().map(|i| index[*i].digest.clone()) != base
                    || (old.is_none() && index.len() >= 256)
                {
                    return;
                }
                let rev = match old {
                    Some(i) => match index[i].rev.checked_add(1) {
                        Some(rev) => rev,
                        None => return,
                    },
                    None => 1,
                };
                let row = ProfileIndexEntry {
                    name: profile.clone(),
                    digest,
                    rev,
                    bytes: text.len() as u32,
                    offer,
                    stale: false,
                    gone: false,
                };
                if let Some(i) = old {
                    index[i] = row;
                } else {
                    index.push(row);
                }
                let _ = self
                    .state
                    .put(&format!("profile/{profile}"), text.into_bytes());
                put(&mut self.state, "profiles", &index);
                crate::skill_offers::refresh_uses(&mut self.state);
            }
            Pending::Allow {
                client,
                profile,
                digest,
                rev,
                skills,
            } => {
                let Some(index) = access::index_checked(&mut self.state) else {
                    return;
                };
                if !index
                    .iter()
                    .any(|p| p.name == profile && p.digest == digest && p.rev == rev && !p.stale)
                {
                    return;
                }
                let Some(raw) = self.state.get(&format!("profile/{profile}")) else {
                    return;
                };
                if access::digest(&raw) != digest {
                    return;
                }
                if access::skill_pins(&mut self.state, &String::from_utf8_lossy(&raw)).as_ref()
                    != Some(&skills)
                {
                    return;
                }
                let Some(fields) = String::from_utf8(raw).ok().and_then(|s| field_digests(&s))
                else {
                    return;
                };
                let mut entries = access::entries(&mut self.state, &client).unwrap_or_default();
                if let Some(e) = entries.iter_mut().find(|e| e.profile == profile) {
                    *e = AccessEntry {
                        profile: profile.clone(),
                        digest,
                        rev,
                        skills: skills.clone(),
                    };
                } else if entries.len() < 64 {
                    entries.push(AccessEntry {
                        profile: profile.clone(),
                        digest,
                        rev,
                        skills: skills.clone(),
                    });
                } else {
                    return;
                }
                put(&mut self.state, &format!("access/{client}"), &entries);
                put(
                    &mut self.state,
                    &format!("access-fields/{client}/{profile}"),
                    &fields,
                );
            }
            Pending::Remove { profile, base } => {
                let Some(mut index) = access::index_checked(&mut self.state) else {
                    return;
                };
                let Some(i) = index
                    .iter()
                    .position(|p| p.name == profile && p.digest == base)
                else {
                    return;
                };
                if !self.names_profile(&profile, Some(stream)).is_empty() {
                    return;
                }
                index.remove(i);
                self.state.delete(&format!("profile/{profile}"));
                put(&mut self.state, "profiles", &index);
                crate::skill_offers::refresh_uses(&mut self.state);
            }
        }
        self.state.delete(&format!("access-ask/{stream}"));
    }
    pub fn manage_on_ended(&mut self, stream: &str) {
        if read::<Value>(&mut self.state, &format!("stream/{stream}"))
            .as_ref()
            .and_then(|v| v.get("kind"))
            .and_then(Value::as_str)
            != Some("access")
        {
            return;
        }
        if read::<BoundStream>(&mut self.state, "manage-ask").is_some_and(|a| a.stream == stream) {
            self.state.delete("manage-ask");
        }
        if read::<BoundStream>(&mut self.state, "manage-lease").is_some_and(|a| a.stream == stream)
        {
            self.state.delete("manage-lease");
        }
        let mut ids = pending(&mut self.state);
        if ids.contains(&stream.to_string()) {
            ids.retain(|id| id != stream);
            put(&mut self.state, "access-asks", &ids);
            self.state.delete(&format!("access-ask/{stream}"));
        }
        self.state.delete(&format!("stream/{stream}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FakeHost, MemState};
    #[test]
    fn ac1_only_the_answer_opens_a_connection_bound_lease() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("k1".into()),
                ..FakeHost::default()
            },
        );
        assert_eq!(
            k.manage_profiles("page", None, 10).unwrap_err().code(),
            "not-owner"
        );
        assert_eq!(
            k.manage_open("local/client").unwrap_err().code(),
            "not-owner"
        );
        let code = k.manage_open("page").unwrap();
        assert_eq!(code.len(), 6);
        assert_eq!(
            k.manage_profiles("page", None, 10).unwrap_err().code(),
            "not-owner"
        );
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        assert!(k.manage_profiles("page", None, 10).is_ok());
        k.host.connection_id = Some("k2".into());
        assert_eq!(
            k.manage_profiles("page", None, 10).unwrap_err().code(),
            "not-owner"
        );
    }
    #[test]
    fn ac2_store_and_allow_wait_for_exact_host_answer() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("k1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        let profile = r#"{"backend":"claude","tools":[]}"#;
        let digest = k.manage_put_profile("page", "p", profile).unwrap();
        assert!(k.state.get("profile/p").is_none()); // AGT-F-1 nothing is stored before the participant confirms in the app
        k.manage_on_item("t2", &serde_json::json!({"type":"refused"}));
        assert!(k.state.get("profile/p").is_none());
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        assert_eq!(k.state.get("profile/p").unwrap(), profile.as_bytes());
        assert_eq!(access::index(&mut k.state)[0].digest, digest);
        k.state.put("clients", br#"["local/c"]"#.to_vec()).unwrap();
        k.manage_allow("page", "local/c", "p").unwrap();
        assert!(k.state.get("access/local/c").is_none()); // AGT-F-56 a client is allowed only after the app's answer
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert_eq!(
            access::entries(&mut k.state, "local/c").unwrap()[0].digest,
            digest
        );
        assert!(k.state.get("access-fields/local/c/p").is_some());
    }
    #[test]
    fn ac2_duplicate_nested_key_is_refused_without_question() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("k1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        assert_eq!(
            k.manage_put_profile("page", "p", r#"{"sandbox":{"network":[],"network":[]}}"#)
                .unwrap_err()
                .code(),
            "refused"
        );
        assert!(!k
            .host
            .calls
            .iter()
            .any(|c| matches!(c, crate::HostCall::AccessAsk { stream, .. } if stream == "t2")));
    }
    #[test]
    fn s221_r1_put_profile_refuses_a_sandbox_without_a_shell_tool_before_consent() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("k1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        let err = k
            .manage_put_profile(
                "page",
                "p",
                r#"{"tools":["Read"],"sandbox":{"enabled":true}}"#,
            )
            .unwrap_err();
        assert_eq!(err.code(), "refused");
        assert!(format!("{err:?}").contains("sandbox"), "{err:?}");
        assert!(!k
            .host
            .calls
            .iter()
            .any(|c| matches!(c, crate::HostCall::AccessAsk { stream, .. } if stream == "t2")));
    }
    #[test]
    fn ac2_restart_drops_question_and_lease_before_access_can_resume() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("k1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", "{}").unwrap();
        assert!(k.state.get("access-ask/t2").is_some());
        k.host.generation += 1;
        assert_eq!(
            k.manage_profiles("page", None, 1).unwrap_err().code(),
            "not-owner"
        );
        assert!(k.state.get("manage-lease").is_none());
        assert!(k.state.get("access-ask/t2").is_none());
    }
    #[test]
    fn ac3_reach_names_shell_network_and_rejects_escape_settings() {
        let safe = r#"{"backend":"claude","tools":["Bash"],"sandbox":{"enabled":true,"network":{"allowedDomains":["example.com"]}}}"#;
        assert!(reach(safe, Some("local/c"))
            .unwrap()
            .contains("Programs and web fetches may reach only: example.com"));
        let unsafe_text =
            r#"{"tools":["Bash"],"sandbox":{"enabled":true,"allowUnsandboxedCommands":true}}"#;
        assert_eq!(reach(unsafe_text, None).unwrap_err().code(), "refused");
    }
    #[test]
    fn ac3_field_digests_use_top_level_defaults_only() {
        let old = field_digests(r#"{"model":"a","subagent-limits":{"live":2}}"#).unwrap();
        let default_written =
            field_digests(r#"{"backend":"claude","model":"b","subagent-limits":{"live":2}}"#)
                .unwrap();
        assert_eq!(changed_fields(Some(&old), &default_written), vec!["model"]);
        let nested =
            field_digests(r#"{"model":"a","subagent-limits":{"live":2,"depth":1}}"#).unwrap();
        assert_eq!(changed_fields(Some(&old), &nested), vec!["subagent-limits"]);
    }
    #[test]
    fn val_field_digest_is_rfc8785_key_order_independent() {
        let a = field_digests(r#"{"subagent-limits":{"live":2,"depth":1}}"#).unwrap();
        let b = field_digests(r#"{"subagent-limits":{"depth":1,"live":2}}"#).unwrap();
        assert!(changed_fields(Some(&a), &b).is_empty());
    }
    #[test]
    fn ac2_remove_requires_a_fresh_answer_and_no_grant() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("k1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", "{}").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.manage_delete_profile("page", "p").unwrap();
        assert!(k.state.get("profile/p").is_some());
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert!(k.state.get("profile/p").is_none());
    }
    #[test]
    fn ac2_superseded_allow_reuses_the_reserved_slot() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("k1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", r#"{"model":"a"}"#)
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.state.put("clients", br#"["local/c"]"#.to_vec()).unwrap();
        k.manage_allow("page", "local/c", "p").unwrap();
        k.manage_put_profile("page", "p", r#"{"model":"b"}"#)
            .unwrap();
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_allow("page", "local/c", "p").unwrap();
        assert_eq!(pending(&mut k.state), vec!["t4", "t5"]);
        assert!(k.state.get("access-ask/t3").is_none());
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert!(k.state.get("access/local/c").is_none());
        k.manage_on_item("t5", &serde_json::json!({"type":"granted"}));
        assert_eq!(access::entries(&mut k.state, "local/c").unwrap()[0].rev, 2);
    }
    #[test]
    fn ac1_access_sink_ignores_other_stream_kinds() {
        let mut k = Kernel::new(MemState::new(), FakeHost::default());
        let value = serde_json::json!({"kind":"provider","session":"s1"});
        put(&mut k.state, "stream/t1", &value);
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t1");
        assert_eq!(read::<Value>(&mut k.state, "stream/t1"), Some(value));
    }
    #[test]
    fn ac1_pairing_code_is_six_rfc4648_base32_characters_of_connection_hash() {
        assert_eq!(code("k1"), "NK47D2");
        assert_eq!(code("k2"), "AFPX42");
        assert_eq!(code("k3"), "F5IFFS");
    }
    #[test]
    fn ac2_pending_allow_reserves_the_sixty_fourth_entry() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("k1".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.state.put("clients", br#"["local/c"]"#.to_vec()).unwrap();
        let text = b"{}";
        let digest = access::digest(text);
        let index: Vec<_> = (0..65)
            .map(|n| ProfileIndexEntry {
                name: format!("p{n}"),
                digest: digest.clone(),
                rev: 1,
                bytes: 2,
                offer: None,
                stale: false,
                gone: false,
            })
            .collect();
        put(&mut k.state, "profiles", &index);
        for n in 0..65 {
            k.state
                .put(&format!("profile/p{n}"), text.to_vec())
                .unwrap();
        }
        let entries: Vec<_> = (0..63)
            .map(|n| AccessEntry {
                profile: format!("p{n}"),
                digest: digest.clone(),
                rev: 1,
                skills: vec![],
            })
            .collect();
        put(&mut k.state, "access/local/c", &entries);
        k.manage_allow("page", "local/c", "p63").unwrap();
        assert_eq!(
            k.manage_allow("page", "local/c", "p64").unwrap_err().code(),
            "refused"
        );
        assert_eq!(pending(&mut k.state), vec!["t2"]);
    }
    #[test]
    fn val_open_replaces_other_connection_question_but_not_lease_until_grant() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("a".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.host.connection_id = Some("b".into());
        k.manage_open("page").unwrap();
        assert_eq!(
            read::<BoundStream>(&mut k.state, "manage-lease")
                .unwrap()
                .connection,
            "a"
        );
        k.host.connection_id = Some("c".into());
        k.manage_open("page").unwrap();
        assert!(k.state.get("stream/t2").is_none());
        assert_eq!(
            read::<BoundStream>(&mut k.state, "manage-lease")
                .unwrap()
                .connection,
            "a"
        );
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert_eq!(
            read::<BoundStream>(&mut k.state, "manage-lease")
                .unwrap()
                .connection,
            "c"
        );
        assert!(k.state.get("stream/t1").is_none());
        k.manage_close("page").unwrap();
        assert!(k.state.get("manage-lease").is_none());
    }
    #[test]
    fn ac2_allow_only_lists_registered_clients() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", "{}").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        assert_eq!(
            k.manage_allow("page", "local/unregistered", "p")
                .unwrap_err()
                .code(),
            "refused"
        );
        assert!(k.state.get("access-ask/t3").is_none());
    }
    #[test]
    fn ac2_allow_rechecks_digest_revision_and_stale_before_writing() {
        for change in ["digest", "rev", "stale", "bytes"] {
            let mut k = Kernel::new(
                MemState::new(),
                FakeHost {
                    connection_id: Some("c".into()),
                    ..FakeHost::default()
                },
            );
            k.manage_open("page").unwrap();
            k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
            k.manage_put_profile("page", "p", "{}").unwrap();
            k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
            k.manage_on_ended("t2");
            put(&mut k.state, "clients", &vec!["local/c"]);
            k.manage_allow("page", "local/c", "p").unwrap();
            let mut index = access::index(&mut k.state);
            match change {
                "digest" => index[0].digest = access::digest(b"different"),
                "rev" => index[0].rev += 1,
                "stale" => index[0].stale = true,
                "bytes" => {
                    k.state.put("profile/p", b"{ }".to_vec()).unwrap();
                }
                _ => unreachable!(),
            }
            put(&mut k.state, "profiles", &index);
            k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
            assert!(
                access::entries(&mut k.state, "local/c").is_none(),
                "{change}"
            );
        }
    }
    #[test]
    fn ac1_manager_pages_clip_to_their_bounds() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        let d = access::digest(b"{}");
        let index: Vec<_> = (0..70)
            .map(|n| ProfileIndexEntry {
                name: format!("p{n}"),
                digest: d.clone(),
                rev: 1,
                bytes: 2,
                offer: None,
                stale: false,
                gone: false,
            })
            .collect();
        put(&mut k.state, "profiles", &index);
        assert_eq!(
            k.manage_profiles("page", None, 0).unwrap_err().code(),
            "refused"
        );
        assert_eq!(k.manage_profiles("page", None, 100).unwrap().len(), 64);
        assert_eq!(
            k.manage_profiles("page", Some("p63"), 100).unwrap().len(),
            6
        );
        let clients: Vec<_> = (0..30).map(|n| format!("local/c{n}")).collect();
        put(&mut k.state, "clients", &clients);
        assert_eq!(
            k.manage_clients("page", None, 0).unwrap_err().code(),
            "refused"
        );
        assert_eq!(k.manage_clients("page", None, 100).unwrap().len(), 16);
    }
    #[test]
    fn ac2_names_profile_reads_withdrawing_once_for_many_clients() {
        let mut k = Kernel::new(MemState::new(), FakeHost::default());
        put(
            &mut k.state,
            "clients",
            &vec!["local/a", "local/b", "local/c"],
        );
        k.state
            .put(
                "withdrawing",
            br#"[{"client":"local/a","profiles":[{"name":"q","below":5}]},{"client":"local/b","profiles":[{"name":"p","below":5}]}]"#.to_vec(),
            )
            .unwrap();
        k.state.reset_counts();
        assert_eq!(k.names_profile("p", None), vec!["local/b"]);
        assert_eq!(
            k.state
                .get_keys()
                .iter()
                .filter(|key| key.as_str() == "withdrawing")
                .count(),
            1
        );
        k.state.put("withdrawing", b"broken".to_vec()).unwrap();
        assert_eq!(
            k.names_profile("p", None),
            vec!["local/a", "local/b", "local/c", "page"]
        );
    }
    #[test]
    fn ac1_restore_with_same_fields_has_no_empty_changed_line() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("a".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", r#"{"mode":"manual","tools":["Read"]}"#)
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.manage_put_profile("page", "p", r#"{ "tools": ["Read"], "mode":"manual" }"#)
            .unwrap();
        let text = k
            .host
            .calls
            .iter()
            .rev()
            .find_map(|call| match call {
                crate::HostCall::AccessAsk {
                    question: AccessQuestion::Store { text, .. },
                    ..
                } => Some(text),
                _ => None,
            })
            .unwrap();
        assert!(!text.contains("Changed:"), "{text}");
    }
    #[test]
    fn val_store_answer_rechecks_base_before_writing() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("a".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", r#"{"model":"first"}"#)
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.manage_put_profile("page", "p", r#"{"model":"second"}"#)
            .unwrap();
        let mut index = access::index(&mut k.state);
        index[0].digest = access::digest(br#"{"model":"changed"}"#);
        put(&mut k.state, "profiles", &index);
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert_eq!(k.state.get("profile/p").unwrap(), br#"{"model":"first"}"#);
    }
    #[test]
    fn val_restore_allow_does_not_claim_empty_changed_fields() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("a".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", r#"{"model":"first"}"#)
            .unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        k.state.put("clients", br#"["local/c"]"#.to_vec()).unwrap();
        k.manage_allow("page", "local/c", "p").unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        let index = access::index(&mut k.state);
        let mut new = index[0].clone();
        new.rev += 1;
        put(&mut k.state, "profiles", &vec![new]);
        k.manage_allow("page", "local/c", "p").unwrap();
        let reach = k
            .host
            .calls
            .iter()
            .rev()
            .find_map(|c| match c {
                crate::HostCall::AccessAsk {
                    question: AccessQuestion::Allow { reach, .. },
                    ..
                } => Some(reach),
                _ => None,
            })
            .unwrap();
        assert!(!reach.contains("Changed since the version"));
    }
    #[test]
    fn val_names_profile_names_only_that_profiles_entries_and_questions() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        for (n, name) in [(2, "p"), (3, "q")] {
            k.manage_put_profile("page", name, "{}").unwrap();
            k.manage_on_item(&format!("t{n}"), &serde_json::json!({"type":"granted"}));
            k.manage_on_ended(&format!("t{n}"));
        }
        put(&mut k.state, "clients", &vec!["local/a", "local/b"]);
        k.manage_allow("page", "local/a", "q").unwrap();
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t4");
        k.manage_allow("page", "local/b", "q").unwrap();
        k.manage_put_profile("page", "q", r#"{"max-turns":2}"#)
            .unwrap();
        assert!(k.names_profile("p", None).is_empty());
        assert_eq!(
            k.names_profile("q", None),
            vec!["local/a", "local/b", "open question"]
        );
    }
    #[test]
    fn val_allow_supersedes_only_its_own_clients_question() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", "{}").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        put(&mut k.state, "clients", &vec!["local/a", "local/b"]);
        k.manage_allow("page", "local/a", "p").unwrap();
        k.manage_allow("page", "local/b", "p").unwrap();
        assert_eq!(pending(&mut k.state), vec!["t3", "t4"]);
    }
    fn leased() -> Kernel<MemState, FakeHost> {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("c".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &serde_json::json!({"type":"granted"}));
        k.manage_put_profile("page", "p", "{}").unwrap();
        k.manage_on_item("t2", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t2");
        put(&mut k.state, "clients", &vec!["local/c"]);
        k
    }
    #[test]
    fn regress_s169_remove_is_refused_while_allowed_and_rechecked_at_answer() {
        let mut k = leased();
        k.manage_allow("page", "local/c", "p").unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        match k.manage_delete_profile("page", "p") {
            Err(KernelError::Refused(rs)) => assert_eq!(rs[0].reason, "allowed for local/c"),
            other => panic!("{other:?}"),
        }
        let mut k = leased();
        k.manage_delete_profile("page", "p").unwrap(); // t3: remove asked
        k.manage_allow("page", "local/c", "p").unwrap(); // t4
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert!(access::index(&mut k.state).iter().any(|r| r.name == "p"));
    }
    #[test]
    fn regress_s169_forget_refuses_entry_question_and_withdrawal() {
        let mut k = leased();
        k.manage_allow("page", "local/c", "p").unwrap();
        assert!(k.manage_forget("page", "local/c").is_err(), "open question");
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        assert!(k.manage_forget("page", "local/c").is_err(), "entry");
        k.state
            .put(
                "withdrawing",
                br#"[{"client":"local/c","profiles":[{"name":"p","below":5}]}]"#.to_vec(),
            )
            .unwrap();
        put(&mut k.state, "access/local/c", &Vec::<AccessEntry>::new());
        assert!(k.manage_forget("page", "local/c").is_err(), "withdrawing");
    }
    #[test]
    fn regress_s169_remove_answer_rechecks_its_base_digest() {
        let mut k = leased();
        k.manage_delete_profile("page", "p").unwrap(); // t3: remove asked on the first bytes
        k.manage_put_profile("page", "p", r#"{"max-turns":2}"#)
            .unwrap(); // t4
        k.manage_on_item("t4", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t4");
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        assert!(access::index(&mut k.state).iter().any(|r| r.name == "p"));
        assert!(k.state.get("profile/p").is_some());
    }
    #[test]
    fn val_allow_supersedes_only_the_same_profiles_question() {
        let mut k = leased();
        k.manage_put_profile("page", "q", "{}").unwrap();
        k.manage_on_item("t3", &serde_json::json!({"type":"granted"}));
        k.manage_on_ended("t3");
        k.manage_allow("page", "local/c", "p").unwrap();
        k.manage_allow("page", "local/c", "q").unwrap();
        assert_eq!(pending(&mut k.state), vec!["t4", "t5"]);
    }
    #[test]
    fn regress_s169_forget_refuses_on_unreadable_withdrawal_state() {
        let mut k = leased();
        k.state.put("withdrawing", b"not json".to_vec()).unwrap();
        assert!(k.manage_forget("page", "local/c").is_err());
        assert_eq!(
            read::<Vec<String>>(&mut k.state, "clients").unwrap(),
            vec!["local/c"]
        );
    }
    fn granted() -> Value {
        serde_json::json!({"type":"granted"})
    }
    fn asks(k: &Kernel<MemState, FakeHost>) -> usize {
        k.host
            .calls
            .iter()
            .filter(|c| matches!(c, crate::HostCall::AccessAsk { .. }))
            .count()
    }
    fn cancelled(k: &Kernel<MemState, FakeHost>, stream: &str) -> bool {
        k.host.calls.contains(&crate::HostCall::CancelStream {
            stream: stream.into(),
        })
    }
    fn refused_with(r: Result<impl std::fmt::Debug, KernelError>, field: &str, reason: &str) {
        match r {
            Err(KernelError::Refused(rs)) => {
                assert_eq!(
                    (rs[0].field.as_str(), rs[0].reason.as_str()),
                    (field, reason)
                )
            }
            other => panic!("{other:?}"),
        }
    }
    fn rows(n: usize) -> Vec<ProfileIndexEntry> {
        (0..n)
            .map(|n| ProfileIndexEntry {
                name: format!("p{n}"),
                digest: access::digest(b"{}"),
                rev: 1,
                bytes: 2,
                offer: None,
                stale: false,
                gone: false,
            })
            .collect()
    }
    /// A profile whose `reach` text is exactly `len` bytes; `pad` differs between versions.
    fn reach_len(len: usize, pad: char) -> String {
        let make = |n: usize| format!(r#"{{"allow":["Read({})"]}}"#, pad.to_string().repeat(n));
        let base = reach(&make(0), None).unwrap().len();
        let text = make(len - base);
        assert_eq!(reach(&text, None).unwrap().len(), len);
        text
    }

    // Mutant: `index.len() >= 256` in `manage_put_profile` removed or made `> 256`.
    #[test]
    fn ac1_put_profile_of_a_new_name_is_refused_at_256_rows_and_asks_nothing() {
        let mut k = leased();
        put(&mut k.state, "profiles", &rows(256));
        let before = asks(&k);
        refused_with(
            k.manage_put_profile("page", "new", "{}"),
            "name",
            "256 profiles",
        );
        assert_eq!(asks(&k), before);
        assert!(pending(&mut k.state).is_empty());
        put(&mut k.state, "profiles", &rows(255));
        k.manage_put_profile("page", "new", "{}").unwrap();
        assert_eq!(asks(&k), before + 1);
    }
    // Mutant: `|| (old.is_none() && index.len() >= 256)` removed from the `Store` answer, or the
    // `old.is_none() &&` part dropped (which would refuse a rewrite of a row at 256).
    #[test]
    fn ac1_store_answer_at_256_rows_writes_no_new_row_but_still_rewrites_a_row() {
        let mut k = leased();
        k.manage_put_profile("page", "new", "{}").unwrap(); // t3, asked at 1 row
        let mut all = access::index(&mut k.state);
        all.extend((0..255).map(|n| ProfileIndexEntry {
            name: format!("x{n}"),
            ..rows(1).remove(0)
        }));
        put(&mut k.state, "profiles", &all);
        assert_eq!(access::index(&mut k.state).len(), 256);
        k.manage_on_item("t3", &granted());
        let index = access::index(&mut k.state);
        assert_eq!(index.len(), 256);
        assert!(index.iter().all(|r| r.name != "new"));
        assert!(k.state.get("profile/new").is_none());
        // a rewrite of an existing row at 256 still lands
        k.manage_put_profile("page", "p", r#"{"max-turns":2}"#)
            .unwrap(); // t4
        k.manage_on_item("t4", &granted());
        assert_eq!(access::index(&mut k.state)[0].rev, 2);
        assert_eq!(
            k.state.get("profile/p").unwrap(),
            br#"{"max-turns":2}"#.to_vec()
        );
    }

    // Mutant: the same-connection early return removed from `manage_open`.
    #[test]
    fn ac2_open_on_the_same_connection_returns_the_code_and_asks_once() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("a".into()),
                ..FakeHost::default()
            },
        );
        let first = k.manage_open("page").unwrap();
        assert_eq!(k.manage_open("page").unwrap(), first);
        assert_eq!(asks(&k), 1);
        assert!(!cancelled(&k, "t1"));
        assert_eq!(
            read::<BoundStream>(&mut k.state, "manage-ask")
                .unwrap()
                .stream,
            "t1"
        );
    }
    // Mutant: the `cancel_stream` or the `stream/<old>` delete of `manage_open` removed.
    #[test]
    fn ac2_open_from_another_connection_cancels_and_forgets_the_replaced_question() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("a".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.host.connection_id = Some("b".into());
        assert_eq!(k.manage_open("page").unwrap(), code("b"));
        assert_eq!(asks(&k), 2);
        assert!(cancelled(&k, "t1"));
        assert!(k.state.get("stream/t1").is_none());
        let ask = read::<BoundStream>(&mut k.state, "manage-ask").unwrap();
        assert_eq!((ask.stream.as_str(), ask.connection.as_str()), ("t2", "b"));
        assert!(k.state.get("stream/t2").is_some());
    }

    // Mutant: any of the three cleanup lines of `manage_close` removed.
    #[test]
    fn ac3_close_cancels_the_lease_stream_and_deletes_its_state() {
        let mut k = leased();
        assert!(!cancelled(&k, "t1"));
        k.manage_close("page").unwrap();
        assert!(cancelled(&k, "t1"));
        assert!(k.state.get("manage-lease").is_none());
        assert!(k.state.get("stream/t1").is_none());
        assert_eq!(k.manage_close("page").unwrap_err().code(), "not-owner");
    }

    // Mutant: the `manage-ask` delete of `manage_on_ended` removed, or its `a.stream == stream`
    // made always true (it would delete the other holder's state).
    #[test]
    fn ac4_ended_manage_question_deletes_only_manage_ask_and_its_stream() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("a".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &granted());
        k.host.connection_id = Some("b".into());
        k.manage_open("page").unwrap(); // t2, the lease (t1) stays
        k.manage_on_ended("t2");
        assert!(k.state.get("manage-ask").is_none());
        assert!(k.state.get("stream/t2").is_none());
        assert!(read::<BoundStream>(&mut k.state, "manage-lease").is_some());
        assert!(k.state.get("stream/t1").is_some());
    }
    // Mutant: the `manage-lease` delete of `manage_on_ended` removed, or its `a.stream == stream`
    // made always true.
    #[test]
    fn ac4_ended_lease_deletes_only_manage_lease_and_its_stream() {
        let mut k = Kernel::new(
            MemState::new(),
            FakeHost {
                connection_id: Some("a".into()),
                ..FakeHost::default()
            },
        );
        k.manage_open("page").unwrap();
        k.manage_on_item("t1", &granted());
        k.host.connection_id = Some("b".into());
        k.manage_open("page").unwrap(); // t2
        k.manage_on_ended("t1");
        assert!(k.state.get("manage-lease").is_none());
        assert!(k.state.get("stream/t1").is_none());
        assert_eq!(
            read::<BoundStream>(&mut k.state, "manage-ask")
                .unwrap()
                .stream,
            "t2"
        );
        assert!(k.state.get("stream/t2").is_some());
    }
    // Mutant: the `access-asks` retain, the `access-ask/<id>` delete or the `stream/<id>` delete
    // of `manage_on_ended` removed.
    #[test]
    fn ac4_ended_profile_question_leaves_the_other_one_and_the_lease() {
        let mut k = leased();
        k.manage_put_profile("page", "q", "{}").unwrap(); // t3
        k.manage_put_profile("page", "r", "{}").unwrap(); // t4
        k.manage_on_ended("t3");
        assert_eq!(pending(&mut k.state), vec!["t4"]);
        assert!(k.state.get("access-ask/t3").is_none());
        assert!(k.state.get("stream/t3").is_none());
        assert!(k.state.get("access-ask/t4").is_some());
        assert!(k.state.get("stream/t4").is_some());
        assert!(read::<BoundStream>(&mut k.state, "manage-lease").is_some());
        assert!(k.state.get("stream/t1").is_some());
    }
    // Mutant: the `!= Some("access")` guard of `manage_on_ended` removed.
    #[test]
    fn ac4_ended_stream_of_another_kind_changes_nothing() {
        let mut k = leased();
        k.manage_put_profile("page", "q", "{}").unwrap(); // t3
        for stream in ["t1", "t3"] {
            put(
                &mut k.state,
                &format!("stream/{stream}"),
                &serde_json::json!({"kind":"provider","session":"s1"}),
            );
        }
        let keys = [
            "manage-lease",
            "access-asks",
            "access-ask/t3",
            "stream/t1",
            "stream/t3",
        ];
        let before: Vec<_> = keys.iter().map(|key| k.state.get(key)).collect();
        k.manage_on_ended("t1");
        k.manage_on_ended("t3");
        let after: Vec<_> = keys.iter().map(|key| k.state.get(key)).collect();
        assert_eq!(before, after);
    }

    // Mutant: `text.len() > 4096` of `reach` removed or made `>=`.
    #[test]
    fn ac5_reach_refuses_a_summary_over_4096_bytes() {
        assert_eq!(reach(&reach_len(4096, 'a'), None).unwrap().len(), 4096);
        let over = format!(r#"{{"allow":["Read({})"]}}"#, "a".repeat(4096));
        refused_with(reach(&over, None), "profile", "too wide to show");
        let mut k = leased();
        let before = asks(&k);
        refused_with(
            k.manage_put_profile("page", "w", &over),
            "profile",
            "too wide to show",
        );
        assert_eq!(asks(&k), before);
    }
    // Mutant: `text.len() > 4096` in `manage_put_profile` removed or made `>=`.
    #[test]
    fn ac5_put_profile_refuses_when_the_new_profile_line_passes_4096() {
        let mut k = leased();
        let line = "\nNew profile".len();
        k.manage_put_profile("page", "fits", &reach_len(4096 - line, 'a'))
            .unwrap();
        let before = asks(&k);
        k.manage_on_ended("t3");
        refused_with(
            k.manage_put_profile("page", "wide", &reach_len(4096 - line + 1, 'a')),
            "profile",
            "too wide to show",
        );
        assert_eq!(asks(&k), before);
    }
    // The same guard on the "Changed:" branch.
    #[test]
    fn ac5_put_profile_refuses_when_the_changed_line_passes_4096() {
        let mut k = leased();
        let line = "\nChanged: allow".len();
        // p is `{}`; the new text changes `allow`
        k.manage_put_profile("page", "p", &reach_len(4096 - line, 'a'))
            .unwrap();
        k.manage_on_ended("t3");
        let before = asks(&k);
        refused_with(
            k.manage_put_profile("page", "p", &reach_len(4096 - line + 1, 'b')),
            "profile",
            "too wide to show",
        );
        assert_eq!(asks(&k), before);
    }
    // Mutant: `reach.len() > 4096` in `manage_allow` removed or made `>=`.
    #[test]
    fn ac5_allow_refuses_when_the_changed_since_line_passes_4096() {
        let line = "\nChanged since the version local/c has: allow".len();
        for (len, ok) in [(4096 - line, true), (4096 - line + 1, false)] {
            let mut k = leased();
            k.manage_allow("page", "local/c", "p").unwrap(); // t3
            k.manage_on_item("t3", &granted());
            k.manage_on_ended("t3");
            k.manage_put_profile("page", "p", &reach_len(len, 'a'))
                .unwrap(); // t4
            k.manage_on_item("t4", &granted());
            k.manage_on_ended("t4");
            let before = asks(&k);
            let r = k.manage_allow("page", "local/c", "p");
            if ok {
                r.unwrap();
                assert_eq!(asks(&k), before + 1);
            } else {
                refused_with(r, "profile", "too wide to show");
                assert_eq!(asks(&k), before);
                assert!(pending(&mut k.state).is_empty());
            }
        }
    }
    // Mutant: the `format!("\\u{{{:04X}}}")` of `shown` changed to lower case or to a bare `{:X}`.
    #[test]
    fn ac5_shown_escapes_non_ascii_as_upper_case_hex_of_at_least_four_digits() {
        // Model and tool names are ASCII by the grammar; an allow rule and a client name are not.
        let json = "{\"allow\":[\"Read(a ~\u{ea}\u{1f600})\"],\"ask\":true}";
        let text = reach(json, Some("local/\u{e9}")).unwrap();
        assert!(
            text.contains("Without asking: Read(a ~\\u{00EA}\\u{1F600})\n"),
            "{text}"
        );
        assert!(
            text.contains("Asks local/\\u{00E9} before each other tool call; local/\\u{00E9} may"),
            "{text}"
        );
    }

    // Mutant: `entries.len() < 64` of the `Allow` answer made `<= 64`, or the branch removed.
    #[test]
    fn ac6_allow_answer_after_the_client_reached_64_entries_writes_no_65th() {
        let mut k = leased();
        let digest = access::digest(b"{}");
        put(&mut k.state, "profiles", &rows(65));
        for n in 0..65 {
            k.state
                .put(&format!("profile/p{n}"), b"{}".to_vec())
                .unwrap();
        }
        let entry = |n: usize| AccessEntry {
            profile: format!("p{n}"),
            digest: digest.clone(),
            rev: 1,
            skills: vec![],
        };
        put(
            &mut k.state,
            "access/local/c",
            &(0..63).map(entry).collect::<Vec<_>>(),
        );
        k.manage_allow("page", "local/c", "p63").unwrap(); // t3
        let mut full: Vec<_> = (0..63).map(entry).collect();
        full.push(entry(64));
        put(&mut k.state, "access/local/c", &full);
        k.manage_on_item("t3", &granted());
        let entries = access::entries(&mut k.state, "local/c").unwrap();
        assert_eq!(entries.len(), 64);
        assert!(entries.iter().all(|e| e.profile != "p63"));
        assert!(k.state.get("access-fields/local/c/p63").is_none());
    }
    // The boundary the other way: the 64th entry is written.
    #[test]
    fn ac6_allow_answer_takes_the_sixty_fourth_entry() {
        let mut k = leased();
        let digest = access::digest(b"{}");
        put(&mut k.state, "profiles", &rows(64));
        for n in 0..64 {
            k.state
                .put(&format!("profile/p{n}"), b"{}".to_vec())
                .unwrap();
        }
        put(
            &mut k.state,
            "access/local/c",
            &(0..63)
                .map(|n| AccessEntry {
                    profile: format!("p{n}"),
                    digest: digest.clone(),
                    rev: 1,
                    skills: vec![],
                })
                .collect::<Vec<_>>(),
        );
        k.manage_allow("page", "local/c", "p63").unwrap();
        k.manage_on_item("t3", &granted());
        assert_eq!(access::entries(&mut k.state, "local/c").unwrap().len(), 64);
        assert!(k.state.get("access-fields/local/c/p63").is_some());
    }

    // The shared host cap is four questions, including skill changes.
    #[test]
    fn ac7_a_fifth_access_question_is_busy_and_asks_nothing() {
        let mut k = leased();
        k.manage_put_profile("page", "q", "{}").unwrap(); // t3
        k.manage_put_profile("page", "r", "{}").unwrap(); // t4
        k.manage_put_profile("page", "s", "{}").unwrap(); // t5
        k.manage_put_profile("page", "t", "{}").unwrap(); // t6
        let before = asks(&k);
        assert_eq!(
            k.manage_put_profile("page", "u", "{}").unwrap_err().code(),
            "busy"
        );
        assert_eq!(
            k.manage_delete_profile("page", "p").unwrap_err().code(),
            "busy"
        );
        assert_eq!(
            k.manage_allow("page", "local/c", "p").unwrap_err().code(),
            "busy"
        );
        assert_eq!(asks(&k), before);
        assert_eq!(pending(&mut k.state), vec!["t3", "t4", "t5", "t6"]);
    }

    // Mutant: `| Pending::Remove { .. }` dropped from the `names_profile` match.
    #[test]
    fn ac8_names_profile_names_an_open_remove_question() {
        let mut k = leased();
        assert!(k.names_profile("p", None).is_empty());
        k.manage_delete_profile("page", "p").unwrap(); // t3
        assert_eq!(k.names_profile("p", None), vec!["open question"]);
        assert!(k.names_profile("p", Some("t3")).is_empty());
    }

    // AC9: survivors of the first `cargo mutants` run that change a behaviour 9.10 states.

    // Mutant: `id != stream` of `cancel_question` made `==`.
    #[test]
    fn ac9_cancel_question_drops_only_its_own_question() {
        let mut k = leased();
        k.manage_put_profile("page", "q", "{}").unwrap(); // t3
        k.manage_put_profile("page", "r", "{}").unwrap(); // t4
        k.cancel_question("t3");
        assert!(cancelled(&k, "t3"));
        assert_eq!(pending(&mut k.state), vec!["t4"]);
        assert!(k.state.get("access-ask/t3").is_none());
        assert!(k.state.get("stream/t3").is_none());
        assert!(k.state.get("access-ask/t4").is_some());
    }

    // Mutant: `profile.len() > 1_048_576` of `manage_put_profile` made `==` or `>=`.
    #[test]
    fn ac9_put_profile_takes_one_mebibyte_and_refuses_one_byte_more() {
        let mut k = leased();
        let at = format!("{{}}{}", " ".repeat(1_048_576 - 2));
        k.manage_put_profile("page", "fits", &at).unwrap();
        let over = format!("{at} ");
        assert_eq!(
            k.manage_put_profile("page", "over", &over)
                .unwrap_err()
                .code(),
            "too-large"
        );
    }
    // Mutant: `|| !grammar_problems(..)` of `manage_put_profile` made `&&`; the `&&` of
    // `valid_profile_text` made `||`; its size and parse guards weakened.
    #[test]
    fn ac9_a_profile_with_a_parse_problem_only_is_refused_and_not_valid() {
        let wrong_type = r#"{"tools":"Read"}"#;
        let (parsed, problems) = parse_profile(wrong_type);
        assert!(!problems.is_empty() && grammar_problems(&parsed).is_empty());
        let mut k = leased();
        let before = asks(&k);
        refused_with(
            k.manage_put_profile("page", "w", wrong_type),
            "profile",
            "invalid profile",
        );
        assert_eq!(asks(&k), before);
        assert!(!valid_profile_text(wrong_type));
        assert!(!valid_profile_text(r#"{"max-turns":2,"max-turns":3}"#));
        assert!(!valid_profile_text(r#"{"model":"é"}"#));
        assert!(valid_profile_text("{}"));
        let at = format!("{{}}{}", " ".repeat(1_048_576 - 2));
        assert!(valid_profile_text(&at));
        assert!(!valid_profile_text(&format!("{at} ")));
    }
    // Mutant: an arm of `default_field` deleted: an absent field must digest as its default.
    #[test]
    fn ac9_absent_fields_digest_as_their_defaults() {
        let bare = field_digests("{}").unwrap();
        let explicit = field_digests(
            r#"{"backend":"claude","mode":"manual","ask":false,"partial":false,"persist":true,
            "subagent-depth":1,"fallback-models":[],"tools":[],"toolsets":[],"delegates":[],
            "allow":[],"deny":[],"subagents":[],"skills":[]}"#,
        )
        .unwrap();
        assert_eq!(changed_fields(Some(&bare), &explicit), Vec::<String>::new());
        let changed = field_digests(r#"{"mode":"plan","ask":true,"persist":false}"#).unwrap();
        assert_eq!(
            changed_fields(Some(&bare), &changed),
            vec!["mode", "ask", "persist"]
        );
    }
    // Mutants: the reach lines of 9.10 (backend, mode, limits, sandbox network).
    #[test]
    fn ac9_reach_states_backend_mode_limits_and_network() {
        let text = reach(r#"{"backend":"openai","model":"gpt-5"}"#, None).unwrap();
        assert!(text.starts_with("ChatGPT, model gpt-5\n"), "{text}");
        assert!(
            !text.contains("Limits:") && !text.contains("Mode:"),
            "{text}"
        );
        for (mode, meaning) in [
            ("accept-edits", "file edits run without asking"),
            ("plan", "plans only, changes nothing"),
            ("dont-ask", "refuses what no rule allows, asks nobody"),
        ] {
            let text = reach(&format!(r#"{{"mode":"{mode}"}}"#), None).unwrap();
            assert!(text.contains(&format!("Mode: {mode}, {meaning}")), "{text}");
        }
        assert!(!reach(r#"{"mode":"manual"}"#, None)
            .unwrap()
            .contains("Mode:"));
        let text = reach(r#"{"max-turns":5}"#, None).unwrap();
        assert!(text.ends_with("Limits: max-turns 5"), "{text}");
        let shell = |network: &str| {
            reach(
                &format!(r#"{{"tools":["Bash"],"sandbox":{{"enabled":true{network}}}}}"#),
                None,
            )
        };
        assert!(shell("")
            .unwrap()
            .contains("Programs and web fetches have no network"));
        let ok =
            shell(r#","network":{"allowedDomains":["b-1.example.com","A.io","a.io"]}"#).unwrap();
        assert!(
            ok.contains("Programs and web fetches may reach only: a.io, b-1.example.com\n"),
            "{ok}"
        );
        assert!(!ok.contains("Web search"), "{ok}");
        // S221: the host's rule (19.3): labels of 1 to 63 bytes, names of at most 253.
        let name = |n: usize| {
            let mut name = ["a".repeat(63).as_str(); 5].join(".");
            name.truncate(n);
            name
        };
        let domains = |d: &str| format!(r#","network":{{"allowedDomains":["{d}"]}}"#);
        assert!(shell(&domains(&name(253))).is_ok());
        for bad in [
            name(254),
            "a".repeat(64),
            String::new(),
            "a_b".into(),
            "127.0.0.1".into(),
            "*.example.com".into(),
            ".example.com".into(),
            "example.com.".into(),
            "-a.example.com".into(),
        ] {
            refused_with(
                shell(&domains(&bad)),
                "profile",
                &format!("sandbox: {bad:?} is not a plain domain name (4.2)"),
            );
        }
        let search = reach(
            r#"{"tools":["WebSearch"],"sandbox":{"enabled":true}}"#,
            None,
        )
        .unwrap();
        assert!(
            search.contains(
                "Programs and web fetches have no network\nWeb search runs on Anthropic's servers and reaches nothing from this computer"
            ),
            "{search}"
        );
        let text = reach(r#"{"ask":true}"#, None).unwrap();
        assert!(
            text.contains("Asks the mod that starts it before each other tool call"),
            "{text}"
        );
    }

    // Mutants: `manage_clients` pagination, standing and asking.
    #[test]
    fn ac9_clients_page_with_standing_and_open_questions() {
        let mut k = leased();
        put(
            &mut k.state,
            "clients",
            &vec!["local/a", "local/b", "local/c"],
        );
        k.manage_put_profile("page", "q", r#"{"max-turns":2}"#)
            .unwrap(); // t3
        k.manage_on_item("t3", &granted());
        k.manage_on_ended("t3");
        let index = access::index(&mut k.state);
        let digest = |name: &str| {
            index
                .iter()
                .find(|r| r.name == name)
                .unwrap()
                .digest
                .clone()
        };
        let entry = |name: &str, digest: String| AccessEntry {
            profile: name.into(),
            digest,
            rev: index.iter().find(|r| r.name == name).unwrap().rev,
            skills: vec![],
        };
        put(
            &mut k.state,
            "access/local/a",
            &vec![entry("p", digest("p"))],
        );
        put(
            &mut k.state,
            "access/local/b",
            &vec![entry("q", access::digest(b"old"))],
        );
        k.manage_allow("page", "local/c", "p").unwrap(); // t4 asks for c only
        let all = k.manage_clients("page", None, 16).unwrap();
        let names: Vec<_> = all.iter().map(|c| c.identity.as_str()).collect();
        assert_eq!(names, ["page", "local/a", "local/b", "local/c"]);
        assert_eq!(all[1].allowed[0].standing, Standing::Current);
        assert_eq!(all[2].allowed[0].standing, Standing::Changed);
        assert!(all[0].asking.is_empty() && all[1].asking.is_empty() && all[2].asking.is_empty());
        assert_eq!(all[3].asking, vec!["t4"]);
        let after_page = k.manage_clients("page", Some("page"), 2).unwrap();
        let names: Vec<_> = after_page.iter().map(|c| c.identity.as_str()).collect();
        assert_eq!(names, ["local/a", "local/b"]);
        let last = k.manage_clients("page", Some("local/b"), 16).unwrap();
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].identity, "local/c");
        assert!(k
            .manage_clients("page", Some("local/c"), 16)
            .unwrap()
            .is_empty());
        // a stale row shows as stale whatever the entry says
        let mut stale = access::index(&mut k.state);
        stale.iter_mut().find(|r| r.name == "p").unwrap().stale = true;
        put(&mut k.state, "profiles", &stale);
        let all = k.manage_clients("page", None, 16).unwrap();
        assert_eq!(all[1].allowed[0].standing, Standing::Stale);
        assert_eq!(all[2].allowed[0].standing, Standing::Changed);
    }

    // Mutants: `manage_forget` unknown-client check and `retain` of `manage_forget`.
    #[test]
    fn ac9_forget_removes_only_that_client_and_refuses_an_unknown_one() {
        let mut k = leased();
        put(&mut k.state, "clients", &vec!["local/a", "local/b"]);
        refused_with(
            k.manage_forget("page", "local/x"),
            "client",
            "not a client of the kernel",
        );
        k.manage_forget("page", "local/a").unwrap();
        assert_eq!(
            read::<Vec<String>>(&mut k.state, "clients").unwrap(),
            vec!["local/b"]
        );
    }
}
