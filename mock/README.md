# Scripted agent sessions

Test-only Watane mod exporting `mods:agent@0.1.0` `sessions`. It is installed in test homes and cloud previews, never published or offered as a participant backend. It has no provider, HTTP, or subscription grants.

The mod's own page installs an answer with `script.install(profile, subject, answer, failed)`. `profile` is the capability role; `subject` is the exact JSON `input` argument to `sessions.start` or `say` (ACP content blocks). `answer` is the exact JSON ACP content block array returned in the agent message. An empty `answer` is allowed only with `failed=true`. `script.clear` removes scripts and sessions. `sessions.profiles` lists the installed roles. A start for an unknown role or subject is refused. Each accepted input writes an agent `message` followed by an `idle` `turn`; `failed=true` writes `idle {failed}`. Scripts are shared fixture data, while sessions and keys belong to the calling client identity.
