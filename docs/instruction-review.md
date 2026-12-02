# Instruction review (09-16)

Suggestions about the order and size of a build's steps and about the pages of
its instruction document — each with a plain reason, the numbers it came from,
and a concrete edit that is applied only when asked, as one undo.

Everything here is local: no network, no model beyond the geometry Litor
already has. The Assistant (09-13) will list these next to its own proposals;
until the two are unified the apply path stays here (see *Seam* below).

## Where it lives

| | |
|---|---|
| `crates/litor_build/src/instructions/review.rs` | the analyser, `Suggestion`, `apply_suggestion` |
| `crates/litor_build/src/instructions/review/tests.rs` | constructed step sequences, the property tests |
| `crates/litor_build/tests/review_real.rs` | the sample and `~/Models/*.litor` (read only), skipped without a library |
| `apps/desktop/src/ui/instructions_review.rs` | the dock, the cards, the toast (plain data in, `Action` out) |
| `apps/desktop/src/app/instructions/review.rs` | runs the review, builds the cards, applies, toasts |
| `apps/desktop/tests/instructions_review_ui.rs` | kittest flow of the dock, and the whole app |

`autostep::Holding` is the "what holds a part" check that `unheld` already was,
made reusable; Generate steps and Review are held to the same rule.

## What it checks

*A part is **held** when it stands on a floor (the bottom of the model or of an
assembly it is in), or is joined to a part an earlier step built, or is joined
by a chain of its own step's parts to either. "Joined" is the rig's link graph
(`Graph::of_rig`). Parts no chain of links ties to a floor cannot be fixed by
reordering and count as held.*

| kind | finds | fix |
|---|---|---|
| Order | a group of parts in a step that nothing holds **and that rests on a part built later** (a later holder directly under it) | the smaller of *pull* (the shortest chain of later parts that reaches something built, built in the group's step) and *defer* (the group, and whatever loses its hold with it, to the first step where it is held); a tie goes to the support |
| Way on (estimated) | a group put on together (at most 12 parts) whose way on, read from its connectors as the step pictures do (`lift`), runs into a part of the same assembly an earlier step built | the group goes to the step before the earliest blocker, if that keeps every part held |
| Base first | a large flat part on the floor (at least 20% of the model's footprint, eight times the median part, at most 12 LDU thick) built after parts that stand on it | into the first step |
| Step size | a step adding more than 12 parts | cut into pieces of about 8, each part held by what is built before it (bottom up, touching parts first, rigid pieces of four or fewer kept whole) |
| Small steps | three or more one-part steps in a row, in one assembly, within 200 LDU | joined in fours |
| Sub-assembly | a rigid piece of the rig of six or more parts, built in three or more steps among mostly other parts | its parts gathered into steps of about six, one after another, where most of it already is |
| Layout | a parts box that shows some of a step's parts, a picture narrower than `grid::picture_need_mm`, text that runs out of its box | the page gets one step to a sheet; the text gets the largest size that fits |

**Order is deliberately narrow.** A printed manual builds many pieces in hand
and puts them on later — in any orientation. A piece only *joined* to later
parts, beside or hanging from them, is not called out of order, and neither is
one waiting for an assembly built in hand that is attached to its own. Of the
shipped sample's 98 parts that go on before anything holds them, one group is
called out; the count of the rest is shown as "may be pieces built in hand".

**Estimated** suggestions are boxes, not shapes. They are never applied by
"Apply all safe ones".

### Ranking, and never contradicting

At most 8 suggestions, ranked by kind and size; each kind keeps a share
(Order 3, Way on 2, Base 1, Size 2, Sub-assembly 2, Layout 2, Small steps 1)
before the rest of the room goes to the next best. Two suggestions that touch a
step or a part in common are never both kept, and the kept ones are applied in
the mind, in rank order, onto the build: one that would leave a part held by
nothing that was held before is dropped. `Review::found` still says how many
of each kind there were, for "and N more".

## Applying

`apply_suggestion(workspace, document, graph, parts, &suggestion, name)`:

1. The edit is a `Restep` — new steps (each straight after a step the model has)
   and parts moved to steps — or a `LayoutFix` (a page's template, a block's
   text size).
2. It is checked against the model as it is now: every part still in the step
   it was found in (`Stale` otherwise), and no part left unheld that was held
   before (`Unsound`). Nothing has changed when it is refused.
3. A `Restep` becomes an `autostep::Plan` and goes through
   `Workspace::apply_steps` — one `Edit::Batch`, one undo. Steps left with no
   part go; steps the builder left empty stay.
4. When the document was current, `InstructionDocument::relink` brings the
   pages in line (new steps get pages after the page of the step before).

Only `StepId` assignments and the document change. Parts, placements,
colours, submodels and connections are the same; the review tests compare them
before and after.

**One undo for both.** The app makes the model edit, then the document edit
(`side_edit`), and joins the two entries (`UndoLog::join_last`): undo and redo
take the model and the document together. "Apply all safe ones" is one undo
as well.

## UI

The right dock in Steps and Pages has **Properties | Review**. Review lists a
card per suggestion: kind, title, the reason with its numbers, what changes
(`4 parts: 3024 ×2, 3023: step 12 to step 40`), **Apply**, **Ignore**, **Show
parts** (selects them in the viewport and goes to their step). **Apply all safe
ones** is off when every suggestion is a guess. Nothing changes without a
click; a toast says what was done, with **Undo**. With nothing to find: "No
problems found with these checks." Ignored suggestions stay out (by key, for
the session) until **Show ignored**. Command palette: *Review instruction
steps*.

## Seam for the Assistant

`Suggestion` is serde (round-trip tested). `review::ProposalItem` is a
documented type alias to it, with a TODO: the Assistant's proposal item takes
its place and `Suggestion` gets `into_proposal_items()`. The Assistant may
list, preview and approve through its own framework, but applying goes through
`apply_suggestion` until the main session unifies the two.

## Measured

On this machine, library present (steps, parts → suggestions found before the
cap of 8; milliseconds for the whole review including the connection read it is
given):

| model | steps | parts | Order | Way on | Base | Size | Small | Sub-assembly | Layout | ms |
|---|---|---|---|---|---|---|---|---|---|---|
| shipped sample | 761 | 2,317 | 1 | 24 | 0 | 3 | 4 | 4 | 1 | 240–430 |
| a user model | 40 | 2,646 | 0 | 4 | 0 | 11 | 0 | 0 | 0 | 80–170 |
| a user model | 13 | 254 | 1 | 0 | 0 | 2 | 0 | 0 | 0 | 1–3 |

Every shown suggestion applied, left the model's parts identical, introduced no
unheld part, and was one undo (`review_real.rs`). Applying the safe ones of a
model together never raised the count of unheld parts, and the rig read again
afterwards had the same links.

## What remains

- Sub-build **×N frames** from identical scattered pieces (needs submodels
  made from the parts, which changes more than step assignments).
- A section heading for a gathered sub-assembly (sections run to the next
  section, so one needs a second to end it).
- Order does not know a piece is built upside down; a manual may build a
  piece inverted and attach it, which reads as "rests on a later part".
- The blocked-way check sweeps boxes; a ray against the real shapes would
  say far fewer things and be right more often.
