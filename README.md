# Agentic harness

## Publishing the agent and Claude Code mods

The human publisher runs `factory/release.sh <publisher-home> <channel-link>`
from a checkout on their Mac, with the Watane app running for that home,
`watane-dev` (v0.1.5-rc.1 or later), Cargo with `wasm32-wasip2`, Node,
`gh`, and Git on `PATH`. Before the first publish, sign in with `gh auth
login`, set the site URL in the Watane app to
`https://raw.githubusercontent.com/<gh-login>/watane-channel/main/`, and copy
the app's full `watane:<public-key>@https://…/` channel link. The script
creates and pushes `<gh-login>/watane-channel` after checking the signed link.
The command builds `claude-code` with the publisher's
`<key>/agent` identity pinned into its logic, publishes and pushes it first,
adds that release to the kernel build, then publishes and pushes `agent`
with its console and profile manager pages.
Only a release whose full key and link match the requested channel is pushed.
The app asks the publisher to sign each release. The signing key stays in
that app on the Mac. The command prints:

```text
claude-code <publisher-key>/claude-code@0.1.0 <channel-link>#claude-code
agent <publisher-key>/agent@0.1.0 <channel-link>#agent
```

For a later release, raise both `provider/wit/world.wit` and
`kernel/wasm/wit/world.wit` package versions, update the kernel's
`mods:claude-code/sessions@…` import and its
`kernel/wasm/wit/deps/claude-code/world.wit` package version to match the
provider, then rerun. The script checks this agreement before the first
signature. A kernel-only change still needs a Claude provider version raise,
since this command publishes Claude first. Clients importing
`mods:agent/sessions@0.1.0` keep using the 0.1.0 release; they must update
their WIT dependency before using a newer kernel release.

If the run stops after Claude is signed but before agent is signed, rerun the
same command. It accepts the already signed Claude release on this home,
pushes its site if needed, then signs and publishes agent. If the site's Git
push fails after either signature, fix GitHub access and rerun; the same
release is reused and its site push retried.

Share `<channel-link>#agent` for a fresh Watane app to follow;
the install plan includes `claude-code` and asks for one whole-plan consent.
The first public channel link will be recorded here after the human's first
publish. The loopback `--loopback` option is for the disposable test identity.
