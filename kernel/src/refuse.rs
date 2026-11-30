//! The refuse table: TECHNICAL 11, for a backend and a model; AGT-F-4.

use crate::error::{Problem, Refusal};
use crate::profile::{model_ok, Backend, Profile};
use serde::Deserialize;

/// The OpenAI models the account lists, each with its reasoning efforts.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Catalog {
    pub models: Vec<CatalogModel>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogModel {
    pub slug: String,
    pub efforts: Vec<String>,
}

const PATH_TOOLS: [&str; 6] = ["Read", "Write", "Edit", "Glob", "Grep", "NotebookEdit"];

pub(crate) fn is_path_rule(rule: &str) -> bool {
    rule.split_once('(')
        .is_some_and(|(name, _)| PATH_TOOLS.contains(&name))
}

/// The tools only the `claude-code-shell` grant holds (4.2).
pub(crate) const SHELL_TOOLS: [&str; 3] = ["Bash", "WebFetch", "WebSearch"];

/// Whether a profile's tools need the `claude-code-shell` grant (4.2).
pub(crate) fn is_shell(p: &Profile) -> bool {
    p.tools.iter().any(|t| SHELL_TOOLS.contains(&t.as_str()))
}

/// A name watane's shell start takes in `sandbox.network.allowedDomains` (host 19.3): 1 to 253
/// bytes, no IP address, no leading or trailing dot, labels of 1 to 63 `A-Za-z0-9-` that neither
/// start nor end with `-`.
pub(crate) fn plain_domain(d: &str) -> bool {
    (1..=253).contains(&d.len())
        && d.parse::<std::net::IpAddr>().is_err()
        && d.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// The network allowlist of a well-formed sandbox (4.2), lowercased, each once, in its order.
pub(crate) fn sandbox_domains(p: &Profile) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let list = p
        .sandbox
        .as_ref()
        .and_then(|s| s.pointer("/network/allowedDomains"))
        .and_then(serde_json::Value::as_array);
    for d in list
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
    {
        let d = d.to_ascii_lowercase();
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// What watane's shell start (host 19.3) would refuse in a Claude profile's sandbox, so the
/// kernel refuses it before any start and before any profile question (4.1, 4.2, 11): shell
/// tools without a sandbox; a sandbox other than `{enabled: true, network?: {allowedDomains}}`
/// (the host writes every other setting itself); more than 64 domains or one that is not a plain
/// name; `ask: true` (the shell run has no permission prompt tool); a `WebFetch` allow (those
/// come only from the domain list); a sandbox without a shell tool (the sandbox is the shell
/// grant's, 4.1: an overlay whose `tools-` takes every shell tool away drops it instead).
pub(crate) fn sandbox_problems(p: &Profile) -> Vec<Problem> {
    let mut o = Vec::new();
    let shell = is_shell(p);
    match &p.sandbox {
        None if shell => o.push(Problem::new(
            "sandbox",
            "tools with Bash, WebFetch or WebSearch need a sandbox (4.2)",
        )),
        None => {}
        Some(sandbox) => {
            let mut bad = |reason: String| o.push(Problem::new("sandbox", reason));
            if !shell {
                bad(
                    "a sandbox is the shell grant's: tools need Bash, WebFetch or WebSearch (4.1)"
                        .into(),
                );
            }
            match sandbox.as_object() {
                None => bad("a sandbox is an object (4.2)".into()),
                Some(obj) => {
                    if obj.get("enabled") != Some(&serde_json::Value::Bool(true)) {
                        bad("enabled must be true (4.2)".into());
                    }
                    for k in obj
                        .keys()
                        .filter(|k| !["enabled", "network"].contains(&k.as_str()))
                    {
                        bad(format!(
                            "{k} is not a sandbox setting a profile may hold: watane sets the rest (4.2)"
                        ));
                    }
                    match obj.get("network") {
                        None => {}
                        Some(serde_json::Value::Object(net)) => {
                            for k in net.keys().filter(|k| *k != "allowedDomains") {
                                bad(format!(
                                    "network.{k} is not a setting a profile may hold: only allowedDomains (4.2)"
                                ));
                            }
                            match net.get("allowedDomains") {
                                Some(serde_json::Value::Array(list)) => {
                                    if list.len() > 64 {
                                        bad("at most 64 allowed domains (4.2)".into());
                                    }
                                    for d in list {
                                        match d.as_str() {
                                            Some(d) if plain_domain(d) => {}
                                            _ => {
                                                bad(format!("{d} is not a plain domain name (4.2)"))
                                            }
                                        }
                                    }
                                }
                                _ => bad(
                                    "network.allowedDomains must be a list of domain names (4.2)"
                                        .into(),
                                ),
                            }
                        }
                        Some(_) => bad("network must be an object (4.2)".into()),
                    }
                }
            }
        }
    }
    if shell && p.ask == Some(true) {
        o.push(Problem::new(
            "ask",
            "with Bash, WebFetch or WebSearch nobody is asked: the shell grant has no permission prompt (4.2)",
        ));
    }
    if shell {
        for r in &p.allow {
            if r == "WebFetch" || r.starts_with("WebFetch(") {
                o.push(Problem::new(
                    "allow",
                    format!("{r}: web fetches are allowed only by the sandbox's domain list (4.2)"),
                ));
            }
        }
    }
    o
}

/// Applies the refuse table; every refusal is returned at once.
pub fn refuse(
    p: &Profile,
    backend: Backend,
    model: &str,
    catalog: Option<&Catalog>,
) -> Vec<Refusal> {
    let mut o: Vec<Problem> = Vec::new();
    let mut add = |f: &str, r: &str| o.push(Problem::new(f, r));
    let model_valid = model_ok(model);
    if !model_valid {
        add("model", "outside [A-Za-z0-9.\\-\\[\\]]{1,64}");
    }
    match backend {
        Backend::Claude => {
            if p.ask_expiry.is_some_and(|s| s != 600) {
                add(
                    "ask-expiry",
                    "Claude Code asks expire after 10 minutes (600 seconds) only",
                );
            }
            for problem in sandbox_problems(p) {
                add(&problem.field, &problem.reason);
            }
            if !p.delegates.is_empty() {
                add("delegates", "refused on claude: delegation is OpenAI only");
            }
            if p.subagent_limits.is_some() {
                add(
                    "subagent-limits",
                    "refused on claude: it limits OpenAI child sessions",
                );
            }
            if p.max_tool_errors.is_some() {
                add("max-tool-errors", "refused on claude");
            }
            if p.max_tokens.is_some() {
                add("max-tokens", "refused on claude");
            }
        }
        Backend::Openai => {
            if !p.fallback_models.is_empty() {
                add("fallback-models", "refused unless empty on openai");
            }
            if !p.tools.is_empty() {
                add("tools", "refused unless empty on openai");
            }
            let allow_paths: Vec<&str> = p
                .allow
                .iter()
                .filter(|r| is_path_rule(r))
                .map(String::as_str)
                .collect();
            if !allow_paths.is_empty() {
                add(
                    "allow",
                    &format!(
                        "an argument rule is refused on openai: {}",
                        allow_paths.join(", ")
                    ),
                );
            }
            let deny_paths: Vec<&str> = p
                .deny
                .iter()
                .filter(|r| is_path_rule(r))
                .map(String::as_str)
                .collect();
            if !deny_paths.is_empty() {
                add(
                    "deny",
                    &format!(
                        "an argument rule is refused on openai: {}",
                        deny_paths.join(", ")
                    ),
                );
            }
            if p.mode
                .as_deref()
                .is_some_and(|m| m != "manual" && m != "dont-ask")
            {
                add("mode", "openai takes manual or dont-ask only");
            }
            for (i, s) in p.subagents.iter().enumerate() {
                if !s.tools.is_empty() {
                    add(
                        &format!("subagents[{i}].tools"),
                        "a subagent with tools is refused on openai",
                    );
                }
            }
            for (i, s) in p.skills.iter().enumerate() {
                if s.files.keys().any(|k| k != "SKILL.md") {
                    add(
                        &format!("skills[{i}].files"),
                        "a skill with files besides SKILL.md is refused on openai",
                    );
                } else if !s.files.contains_key("SKILL.md") {
                    add(
                        &format!("skills[{i}].files"),
                        "an OpenAI skill needs SKILL.md",
                    );
                }
            }
            if p.sandbox.is_some() {
                add("sandbox", "refused unless absent on openai");
            }
            if p.max_budget_usd.is_some() {
                add("max-budget-usd", "refused on openai");
            }
            if let Some(v) = &p.subagent_limits {
                for (k, x) in v.as_object().into_iter().flatten() {
                    let f = format!("subagent-limits.{k}");
                    match k.as_str() {
                        "live" if !x.as_u64().is_some_and(|n| (1..=20).contains(&n)) => {
                            add(&f, "a whole number from 1 to 20");
                        }
                        "depth" if x.as_u64() != Some(1) => add(&f, "only 1"),
                        "live" | "depth" => {}
                        _ => add(&f, "not a subagent-limits key (live, depth)"),
                    }
                }
            }
            if let (Some(c), true) = (catalog, model_valid) {
                match c.models.iter().find(|m| m.slug == model) {
                    None => add("model", "not a slug the account lists in /v1/models"),
                    Some(m) => {
                        if p.effort.as_ref().is_some_and(|e| !m.efforts.contains(e)) {
                            add("effort", "the model does not list that effort level");
                        }
                    }
                }
            }
        }
    }
    o.iter().map(|x| x.refusal(backend, model)).collect()
}
