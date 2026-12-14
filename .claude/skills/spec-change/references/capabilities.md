# Capabilities: splitting a unit into parts with their own documents

Shared by `spec-change`, `spec-check` and `spec-adopt`; `scripts/spec-lint.sh` checks the mechanical
part. Why: `usage.md`. Words as in `language.md`.

## What a capability is

A unit is the project (its spec folder) or one subsystem. A capability is a part of a unit with one
responsibility and its own `VISION.md`, `FUNCTIONAL.md` and `TECHNICAL.md` in a folder inside its
parent's folder (`host/agent/`, `spec/sync/`). Its parent is the unit or the capability it was split
from.

- Every level has a VISION, and each is governed by its parent's: the project VISION, a subsystem's
  charter, a capability's charter (`vision.md`). A capability charter says what the capability is
  for, and so when work is rightly added to it, changed or removed, and when new work belongs in a
  sibling, the parent, or a new capability instead. Its Goals served cites goals its parent serves;
  its Never lines name the sibling or parent that owns what it refuses. A charter never contradicts
  its parent's: a conflict is fixed in the lower one (the chain decides).
- Charter text is the human's, like every vision sentence (`spec-change` step 5, C1): an agent
  drafts a new or reworded charter as a proposal, and the human approves it before it merges.
- A unit with capabilities keeps its `FUNCTIONAL.md` and `TECHNICAL.md` as indexes: what spans the
  capabilities, and the map to them. A unit without capabilities is unchanged.
- A capability must align with an implementation unit: a repository, a crate, a module or a
  folder. The index names it. When no code unit matches yet, the split must name the one the code
  moves to, or the split is not natural (below).
- A capability may split again: the split check (below) applies to it as to a unit, and its
  children sit in its folder (`host/runtime/limits/`). Ids and section numbers stay the unit's, at
  every depth. Its FUNCTIONAL and TECHNICAL then become indexes of their own, and its parent's index
  row keeps pointing at it.
- `[spec] capabilities` in `factory/config.toml` lists each capability folder
  (`capabilities = ["host/agent", "host/catalog"]`), on one line. Without `[spec] levels`
  `spec-lint` guesses them: a folder in a unit's or a capability's folder with a FUNCTIONAL and a
  TECHNICAL.

## Ids and section numbers

- A capability's ids carry its unit's prefix (`host:F-AGENT-3`; in a flat project no prefix). An
  item that moves between capabilities of one unit keeps its id: ids are never renamed
  (`links.md`), and the move changes no scope. A move to another unit is a placement change
  (`placement.md`): it goes up the decision ladder.
- A unit numbers its TECHNICAL sections once, across its index and its capabilities: section 6.6
  exists in exactly one of them, so `TECHNICAL 6.6` in a `//!` line resolves without naming the
  file (`spec-lint` M9, M11). A split keeps every number; a new section takes the next unused
  top-level number of the unit. Never renumber: code, tests and records cite the numbers.
- The index's capability table lists the section numbers each capability holds, so a reader who
  has a number finds its document in one hop.

## The split check

Run it on every change to a unit's or a capability's FUNCTIONAL or TECHNICAL (`spec-change` step 5),
on adoption (`spec-adopt`), and in `spec-check full`, which reports candidates. It asks whether the
documents just changed contain a natural split. No size threshold: complexity warrants a
capability, and cohesion and coupling decide where the line goes.

1. Group the requirements (and the TECHNICAL sections that realise them) by what changes together:
   the terms they use, the state they read or write, the code unit that builds them, the actor or
   trigger they answer.
2. A group G is a natural capability when all four hold:
   - cohesion: one line "G knows / does / decides `<object>`" covers every requirement in it;
   - coupling: the rest of the unit reaches G through an offer that is stated as behaviour in a few
     requirements, and fewer citations cross the line than stay inside either side;
   - code: G matches one code unit, or one the code can move to without splitting another module;
   - complexity: a slice inside G can be built and validated from G's documents and the index,
     without reading the rest of the unit.
3. When all four hold, take the split. When any fails, do not split: record
   `split check: none (<the test that failed>)` in the change's `LOG.md` entry. A forced split, one
   whose offer is wider than either side or that separates requirements always changed together,
   costs more than the size it saves.
4. The inverse holds too: two capabilities whose changes keep touching both, or whose offer has
   grown past either side, merge. Record it the same way.
5. More than one natural split: take the one with the narrowest offer first, then run the check
   again on what remains.

## Taking a split

A split changes form, not meaning (the meaning test, `spec-adopt`), so it is its own commit, never
mixed with a change of content.

1. Create the capability folder with its three documents from the templates below. Draft the
   charter (`vision.md`) as a proposal: the human approves it (above).
2. Move requirements, scenarios and TECHNICAL sections whole, with their ids and section numbers.
   Regroup requirements into areas that name what the capability does; an area heading is form,
   and it carries `(serves ...)` like any area.
3. State the offer: in the providing capability's FUNCTIONAL as behaviour, in its TECHNICAL as
   signatures. A requirement that spans capabilities stays in the index FUNCTIONAL.
4. Add the capability's row to both indexes and its folder to `[spec] capabilities`.
5. Records found on the way (build plans, per-step cut lists, answered-question narratives,
   "implemented in" notes) go to the unit's record file (`NOTES.md`, or `LOG.md` for decisions),
   by the record test (`placement.md`); a rule found only in a record is extracted and listed, as
   `spec-adopt` step 5 says.
6. Add a `LOG.md` entry in the unit's folder: `split: <unit> into <capabilities>`, the four tests
   with their evidence, and where each section and requirement went.
7. Run `spec-lint`: the same ids defined, every section citation resolving, no new finding.

## Templates

Each line names the reader it serves (`usage.md`). (S) applies when the unit is a subsystem.

Index FUNCTIONAL, read whole as a map:

```
# <unit>: functional specification
<one paragraph>    What the unit does as a whole; how ids are cited.
## Capabilities    | Capability | Responsibility (one line) | Offers to the others | Code | Sections |
                   The capability cell links its FUNCTIONAL (for agent: a link to `agent/FUNCTIONAL.md`).
## Terms           Terms more than one capability uses (S: only terms new to this subsystem).
## Requirements    Only what spans capabilities or concerns the unit as a whole.
### <n.m> <Area> (serves ...)
## Scenarios       Those that cross capabilities. | Scenario | Requirements |
## Later
## Open            (may)
```

Index TECHNICAL, read whole as a map:

```
# <unit>: technical specification
## <n>. Constraints   Realises: –  facts every capability relies on (stack, crate, platforms).
## <n>. Parts         Realises: –  | Capability | Sections | Code | Depends on |, then the rules
                      for what may depend on what.
## <n>. Shared        Realises: ...  the public facade, errors, names and formats more than one
                      capability uses.
## <n>. Security      Realises: ...  properties that span capabilities; each names its enforcer.
## <n>. Provides / Needs (S)  to and from other subsystems.
## <n>. Test plan     Realises: –  fixtures shared by the capabilities.
## Decisions          | Rule in force | Reason | Cost to undo |
## Not designed yet
```

Capability VISION: the charter template in `vision.md`, marked (C), read by whoever places work
under the parent.

Capability FUNCTIONAL, read whole by a slice that touches it:

```
# <unit> <capability>: functional specification
<one paragraph>    Its responsibility (the index row) and its offer; free of technology.
## Terms           Only terms new to this capability.
## Requirements
### <n.m> <Area> (serves V.., <unit>:V..)
- **<prefix>F-<AREA>-<n>** When <trigger>, <product> <response>.
## Offer           (should) What the other capabilities may ask of it, as behaviour.
## Scenarios       | Scenario | Requirements |
## Later
## Open            (may)
```

Capability TECHNICAL, read by section number:

```
# <unit> <capability>: technical specification
<one paragraph>    How it realises its FUNCTIONAL; its section numbers in the unit.
## <n>. Interface  Realises: ...  public signatures, only here.
## <n>. Formats    Realises: ...  byte-level formats it owns.
## <n>. Behaviour  Realises: ...  per requirement group: algorithm, limits, errors.
## <n>. Security   Realises: ...  the properties it holds.
## <n>. Needs      Realises: –  from sibling capabilities and other units, each with its reason.
## <n>. Test plan  Realises: –  | Requirement | Test kind | Where |
## Decisions       | Rule in force | Reason | Cost to undo |
## Not designed yet
```

The section titles are the default order; a split keeps the existing sections under their numbers
and need not rename them, because renaming is a separate change with no meaning in it.
