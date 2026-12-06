
## Publishing the agent and Claude Code mods

The human publisher runs `factory/release.sh <publisher-home> <channel-link>`
from a checkout on their Mac, with the Watane app running for that home,
`watane-dev` (v0.1.5-rc.1 or later), Cargo with `wasm32-wasip2`, Node,
`gh`, and Git on `PATH`. The channel link is the public HTTPS link shown by
the publisher's app. The command builds `claude-code` with the publisher's
`<key>/agent` identity pinned into its logic, publishes and pushes it first,
adds that release to the kernel build, then publishes and pushes `agent`.
The app asks the publisher to sign each release. The signing key stays in
that app on the Mac. The command prints:

```text
claude-code <publisher-key>/claude-code@0.1.0 <channel-link>#claude-code
agent <publisher-key>/agent@0.1.0 <channel-link>#agent
```

For a later release, increase each mod's version in its `wit/world.wit`
(the provider and kernel can use different versions), then rerun the same
command. A version already on the channel is refused; the command does not
republish it. Share `<channel-link>#agent` for a fresh Watane app to follow;
the install plan includes `claude-code` and asks for one whole-plan consent.
The first public channel link will be recorded here after the human's first
publish. The loopback `--loopback` option is for the disposable test identity.
