# How each document is used, and what good use looks like

Shared by `spec-change`, `spec-check` and `spec-adopt`. The templates in `vision.md`,
`functional.md`, `technical.md` and `capabilities.md` follow from this page: each section of a
template is there because a reader below needs it, and nothing else belongs in it. Words as in
`language.md`.

## Readers and their questions

| Document | Reader | The question they bring | How they read it |
|---|---|---|---|
| project VISION | the human; the deputy choosing the next slice; any agent settling a conflict; a newcomer | why does this exist, what will it never be, what comes first | whole, rarely; cites goals and non-goals by id |
| subsystem VISION (charter) | whoever places work (the placement test); a newcomer to the part | does this work belong here | the responsibilities and never lines only |
| capability VISION (charter) | whoever places work inside the parent; a slice that would add, change, remove or move behaviour of the capability | does this belong here, or in a sibling, the parent or a new capability | the responsibilities and never lines only |
| index FUNCTIONAL (a unit with capabilities) | a newcomer; the deputy cutting a slice | which capability owns what, and what spans them | whole: it is a map |
| FUNCTIONAL (a unit without capabilities, or a capability) | the implementer, validator and user-sim of a slice | what must a person or caller observe | whole for the part the slice touches; by id from a brief |
| index TECHNICAL | the foreman; an implementer crossing capabilities | how the capabilities fit, what they share, what is guarded | whole: it is a map |
| TECHNICAL (a unit without capabilities, or a capability) | the implementer; the validator checking fit | how does it work today: signatures, formats, algorithms, limits, errors | by section number, from a `//!` line or a brief |
| `LOG.md`, `NOTES.md`, `PLAN.md`, a PR | anyone asking why or when | how did it get this way | by search; never as a rule |

## What good use looks like

- A reader finds the current rule in at most two hops: the unit's index names the capability, the
  capability's document states the rule. A reader who has to read history to learn what holds
  today is reading a record in a contract.
- A slice reads the documents of the capabilities it touches, whole, and nothing else of the unit
  except its index. When a slice must read more, either the slice is wider than one capability (the
  deputy's call) or the capabilities are cut along the wrong line (the split check,
  `capabilities.md`).
- Each sentence of a contract is true of the product today, or is marked as later, open or not
  designed yet. Two live versions are both today: describe each as current ("0.1.0 mods ...; 0.2.0
  mods ..."). When one goes, which step removes it is a plan fact, never a contract sentence.
- A change to the code that changes a rule changes the TECHNICAL in the same PR. The story of the
  change goes into the commit, the PR, `LOG.md` or `NOTES.md`, never into the contract.
- A document is read whole by its reader. When its reader can no longer read it whole for one
  slice, that is a signal to run the split check, not a threshold: complexity warrants a
  capability, and cohesion and coupling decide where it goes.

## Failures this prevents

Each was found in a real project before this page existed.

- A FUNCTIONAL organised by build step ("Step 1: Make", "Step 11"): a roadmap, not a contract. Areas
  name what the product does; when it was built is a record.
- Requirements followed by version diaries ("implemented in S443 (A3)", "removed in A4"): the
  reader cannot tell which sentence holds today.
- A TECHNICAL holding the build plan, a per-slice cut list and answered questions with test names
  as evidence: tens of thousands of words of history around the rules, so the rules are not read.
- One document per subsystem regardless of complexity: the largest grew past what any reader reads
  whole, so readers grep, and grep misses the sentence that contradicts the one they found.
