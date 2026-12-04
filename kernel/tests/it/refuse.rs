use crate::parse;
use agent_kernel::{refuse, Backend, Catalog, CatalogModel};
use serde_json::json;

fn names(doc: serde_json::Value, b: Backend, model: &str, cat: Option<&Catalog>) -> Vec<String> {
    let (p, ps) = parse(&doc.to_string());
    assert!(ps.is_empty(), "{ps:?}");
    refuse(&p, b, model, cat)
        .into_iter()
        .map(|r| r.field)
        .collect()
}

#[test]
fn ac7_openai_refuses_every_field_at_once() {
    let doc = json!({
        "tools": ["Read", "Edit"], "sandbox": {"enabled": true}, "max-budget-usd": 2,
        "allow": ["Read(./src/**)"], "fallback-models": ["gpt-y"], "mode": "plan",
        "subagents": [{"name": "a", "description": "d", "prompt": "p", "tools": ["Read"]}],
        "skills": [{"name": "s", "files": {"SKILL.md": "x", "extra.txt": "y"}}]
    });
    let (p, ps) = parse(&doc.to_string());
    assert!(ps.is_empty());
    let rs = refuse(&p, Backend::Openai, "gpt-x", None);
    let mut f: Vec<&str> = rs.iter().map(|r| r.field.as_str()).collect();
    f.sort();
    let mut want = [
        "tools",
        "sandbox",
        "max-budget-usd",
        "allow",
        "fallback-models",
        "mode",
        "subagents[0].tools",
        "skills[0].files",
    ];
    want.sort();
    assert_eq!(f, want); // AGT-F-4 every unhonoured field named at once
    assert!(rs
        .iter()
        .all(|r| r.backend == "openai" && r.model == "gpt-x" && !r.reason.is_empty()));
}

#[test]
fn ac7_openai_accepts_the_plain_profile() {
    let doc = json!({"allow": ["Bash(git status:*)"], "mode": "dont-ask",
        "ask-expiry": 30});
    assert!(names(doc, Backend::Openai, "gpt-x", None).is_empty());
}

#[test]
fn ac8_claude_ask_expiry_and_sandbox() {
    assert_eq!(
        names(json!({"ask-expiry": 60}), Backend::Claude, "m", None),
        ["ask-expiry"]
    );
    assert!(names(json!({"ask-expiry": 600}), Backend::Claude, "m", None).is_empty());
    for t in ["Bash", "WebFetch", "WebSearch"] {
        assert_eq!(
            names(json!({"tools": [t]}), Backend::Claude, "m", None),
            ["sandbox"]
        );
    }
    assert!(names(
        json!({"tools": ["Bash"], "sandbox": {"enabled": true}}),
        Backend::Claude,
        "m",
        None
    )
    .is_empty());
    assert!(names(json!({"tools": ["Read"]}), Backend::Claude, "m", None).is_empty());
}

#[test]
fn ac9_catalog_checks_model_and_effort() {
    let cat = Catalog {
        models: vec![CatalogModel {
            slug: "gpt-x".into(),
            efforts: vec!["low".into(), "high".into()],
        }],
    };
    let d = || json!({"effort": "max"});
    assert_eq!(names(d(), Backend::Openai, "gpt-q", Some(&cat)), ["model"]);
    assert_eq!(names(d(), Backend::Openai, "gpt-x", Some(&cat)), ["effort"]);
    assert!(names(
        json!({"effort": "low"}),
        Backend::Openai,
        "gpt-x",
        Some(&cat)
    )
    .is_empty());
    assert!(names(d(), Backend::Openai, "gpt-q", None).is_empty());
}

#[test]
fn ac9_model_argument_grammar_on_both_backends() {
    for b in [Backend::Claude, Backend::Openai] {
        assert_eq!(names(json!({}), b, "bad model", None), ["model"]);
        assert_eq!(names(json!({}), b, "", None), ["model"]);
        assert_eq!(names(json!({}), b, &"a".repeat(65), None), ["model"]);
        assert!(names(json!({}), b, "claude-opus-5-5[1m]", None).is_empty());
    }
    assert_eq!("openai".parse::<Backend>(), Ok(Backend::Openai));
    assert!("x".parse::<Backend>().is_err());
}

#[test]
fn s148_ac2_single_file_skills_are_accepted_by_both_backends() {
    let doc = json!({"skills": [{"name": "s", "files": {"SKILL.md": "x"}}]});
    assert!(names(doc.clone(), Backend::Openai, "gpt-x", None).is_empty());
    assert!(names(doc, Backend::Claude, "m", None).is_empty());
}

/// S221 (4.1, 4.2, 11): what watane's shell start refuses, the kernel refuses first, by field.
#[test]
fn s221_ac1_shell_profile_refusals_mirror_the_host() {
    let shell = |extra: serde_json::Value| {
        let mut doc = json!({"tools": ["Read", "Bash", "WebFetch", "WebSearch"],
            "sandbox": {"enabled": true, "network": {"allowedDomains": ["example.com", "Docs.RS"]}}});
        for (k, v) in extra.as_object().unwrap() {
            doc[k] = v.clone();
        }
        names(doc, Backend::Claude, "m", None)
    };
    assert!(shell(json!({})).is_empty());
    assert!(shell(json!({"sandbox": {"enabled": true}})).is_empty());
    assert!(
        shell(json!({"sandbox": {"enabled": true, "network": {"allowedDomains": []}}})).is_empty()
    );
    for bad in [
        json!({"enabled": false}),
        json!({}),
        json!({"enabled": true, "allowUnsandboxedCommands": true}),
        json!({"enabled": true, "excludedCommands": ["git"]}),
        json!({"enabled": true, "failIfUnavailable": false}),
        json!({"enabled": true, "network": {"allowedDomains": ["a.com"], "allowUnixSockets": ["/x"]}}),
        json!({"enabled": true, "network": {"allowLocalBinding": true}}),
        json!({"enabled": true, "network": ["a.com"]}),
        json!({"enabled": true, "network": {"allowedDomains": "a.com"}}),
        json!({"enabled": true, "network": {"allowedDomains": ["*.a.com"]}}),
        json!({"enabled": true, "network": {"allowedDomains": ["10.0.0.1"]}}),
        json!({"enabled": true, "network": {"allowedDomains": ["a.com:443"]}}),
        json!({"enabled": true, "network": {"allowedDomains": ["https://a.com"]}}),
        json!({"enabled": true, "network": {"allowedDomains": [7]}}),
        json!({"enabled": true, "network": {"allowedDomains": (0..65).map(|n| format!("d{n}.com")).collect::<Vec<_>>()}}),
    ] {
        assert!(
            shell(json!({"sandbox": bad.clone()}))
                .iter()
                .all(|f| f == "sandbox")
                && !shell(json!({"sandbox": bad.clone()})).is_empty(),
            "{bad}"
        );
    }
    assert_eq!(shell(json!({"ask": true})), ["ask"]);
    assert!(shell(json!({"ask": false})).is_empty());
    assert_eq!(
        shell(json!({"allow": ["WebFetch(domain:evil.com)"]})),
        ["allow"]
    );
    assert_eq!(shell(json!({"allow": ["WebFetch"]})), ["allow"]);
    assert!(shell(json!({"allow": ["Bash(git status)", "WebSearch"]})).is_empty());
    // Without a shell tool the file grant's rules stand: `ask` and a sandbox's absence are fine.
    assert!(names(
        json!({"tools": ["Read"], "ask": true}),
        Backend::Claude,
        "m",
        None
    )
    .is_empty());
    assert_eq!(
        names(
            json!({"tools": ["Read"], "sandbox": {"enabled": true, "x": 1}}),
            Backend::Claude,
            "m",
            None
        ),
        ["sandbox", "sandbox"]
    );
}

/// S221 (4.1): the launch carries the sandbox only to the shell grant; an overlay that takes
/// every shell tool away leaves a launch `claude-code.start` takes.
#[test]
fn s221_ac1_launch_keeps_the_sandbox_only_with_a_shell_tool() {
    let sandbox = json!({"enabled": true, "network": {"allowedDomains": ["example.com"]}});
    let (p, _) = parse(&json!({"tools": ["Read", "Bash"], "sandbox": sandbox}).to_string());
    let doc: serde_json::Value = serde_json::from_str(&agent_kernel::launch::launch(
        "dev", &p, true, "scratch", None,
    ))
    .unwrap();
    assert_eq!(doc["sandbox"], sandbox);
    let (p, _) = parse(&json!({"tools": ["Read"], "sandbox": sandbox}).to_string());
    let doc: serde_json::Value = serde_json::from_str(&agent_kernel::launch::launch(
        "dev", &p, true, "scratch", None,
    ))
    .unwrap();
    assert!(doc.get("sandbox").is_none(), "{doc}");
}

/// S221 r1 F1.1 (4.1, 11): a sandbox belongs to the shell grant; a profile that holds one without
/// a shell tool is refused, field `sandbox`, before any start.
#[test]
fn s221_r1_sandbox_without_a_shell_tool_is_refused() {
    for doc in [
        json!({"tools": ["Read"], "sandbox": {"enabled": true}}),
        json!({"sandbox": {"enabled": true, "network": {"allowedDomains": ["example.com"]}}}),
    ] {
        assert_eq!(
            names(doc.clone(), Backend::Claude, "m", None),
            ["sandbox"],
            "{doc}"
        );
    }
}

/// S221 r1 F1.1 (4.1): an overlay whose `tools-` takes every shell tool away drops the sandbox,
/// so the launch is the file grant's and `check` refuses nothing; one shell tool left keeps it.
#[test]
fn s221_r1_overlay_taking_the_shell_tools_drops_the_sandbox() {
    let profile =
        json!({"tools": ["Read", "Bash", "WebSearch"], "sandbox": {"enabled": true}}).to_string();
    let all = json!({"tools-": ["Bash", "WebSearch"]}).to_string();
    assert!(agent_kernel::check(&profile, &all, Backend::Claude, "m", None).is_empty());
    let (p, _) = parse(&profile);
    let (o, _) = agent_kernel::parse_overlay(&all);
    assert!(agent_kernel::apply_overlay(&p, &o).0.sandbox.is_none());
    let one = json!({"tools-": ["Bash"]}).to_string();
    let (o, _) = agent_kernel::parse_overlay(&one);
    assert!(agent_kernel::apply_overlay(&p, &o).0.sandbox.is_some());
    assert!(agent_kernel::check(&profile, &one, Backend::Claude, "m", None).is_empty());
}
