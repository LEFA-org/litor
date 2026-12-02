# Litor

Native brick creator app — BUILD workspace prototype.

This repository implements a vertical slice of
[`docs/litor_architecture_v0.2.md`](docs/litor_architecture_v0.2.md): load parts,
assemble them, and see the weight, connections and balance update as you build.

![demo](litor-scratch/demo.png)

**Using Litor** — installing it, the LDraw library, opening and saving,
recovery, the five workspaces, exporting and LEFA: the user guide is
[`docs/user`](docs/user/README.md) (Korean), with an English version in
[`docs/user/en`](docs/user/en/README.md). The app opens it from Help › User
guide.

## Run

```sh
cargo run -p litor-desktop        # the editor
cargo t                           # 545 tests, incl. a headless GPU render
                                  # and Korean IME composition
cargo t1 litor_snap               # one crate — the loop to work in
cargo c                           # type-check only, no linking
cargo tw                          # everything, examples included; run before a commit
```

`cargo t` and friends are aliases defined in [`.cargo/config.toml`](.cargo/config.toml).
They exist because plain `cargo test` also builds the seventy-odd diagnostic
programs under `examples/`, which no test runs and which cost more to link than
the tests cost to run. `cargo tw` is the one that does build them, so a rotted
example is still caught before it is committed.

The tests want the real LDraw library, and reading the header of all 26 000
part files takes about four seconds. That scan is cached under
`~/Library/Caches/litor`, keyed on a fingerprint of the library, so only the
first run after the library changes pays for it. Delete the directory to force
a rescan, or set `LITOR_NO_SCAN_CACHE=1` to bypass the cache entirely.

Without a library, the ninety-odd tests that need one skip themselves — and
say so: each prints `SKIPPED (no LDraw library): <test>` (seen with
`--nocapture`) and appends that line to the file `LITOR_SKIP_LOG` names, if
it is set. `LITOR_REQUIRE_LDRAW=1` makes such a skip a failure instead. CI
sets both, after downloading the official library (see
[`.github/workflows/ci.yml`](.github/workflows/ci.yml)), so a run that lost
the library cannot pass.

```sh
cargo run -p litor_render --example offscreen -- out.png 1600 1000 showcase
cargo run --release -p litor_ldraw --example survey    # pipeline report
cargo run --release -p litor_ldraw --example weights   # weight calibration
cargo run --release -p litor_render --example stress   # frame cost vs part count
cargo run --release -p litor_render --example contactsheet -- sheet.png brick
cargo run --release -p litor_photo --example lighting_sheet -- lights.png
cargo probe ball_check                                 # a litor_build probe
```

The offscreen example renders the sample model to a PNG without opening a
window — useful over SSH, and the seed of the PHOTO export path.

## Controls

| | |
|---|---|
| Drag | Orbit |
| Shift + drag, middle drag | Pan |
| Scroll | Zoom |
| Click | Apply the active tool (Place / Select / Paint / Delete) |
| `Option` (`Alt`) + drag | Drag a copy of a part, or of the selection along a gizmo arrow; `Shift` + drag moves a single LDU |
| `Tab` / `Shift Tab` | Move the keyboard focus; `Space` presses what it is on |
| `R` / `Shift R` | Rotate the held part, or the selection |
| Rotate, then type in the box by the ring | Turn the selection by any angle: `Enter` turns, `Tab` the next axis, `Esc` cancels |
| Arrows / `Shift` + ↑↓ | Nudge the selection along the floor, the way the screen faces / up and down |
| `Delete` | Remove the selection |
| `F` / `Shift F` | Frame the selection (the model when nothing is selected) / the whole model |
| `⌘Z` / `⌘⇧Z` | Undo / redo |

## What works

- **LDraw import** — `.dat`/`.ldr` parser with full BFC winding (`CERTIFY`,
  `INVERTNEXT`, negative-determinant mirrors), Y-down to Y-up conversion,
  crease-angle normal generation, the official 322-colour `LDConfig` palette,
  and connector extraction from named primitives. Measured across the whole
  official library: 20,834 parts loaded, **zero inverted faces in 49M
  triangles**, **100% stud-extraction accuracy** on the self-grading ground
  truth set. See §7.5 of the architecture doc.
- **Part catalog** — the whole library, around 20,800 parts, **loaded lazily**:
  listing them costs one pass over their first lines, and geometry is resolved
  only for parts a model actually uses. Footprints are read off part names where
  they state one and measured from the bounding box otherwise; weights come from
  reference measurements where we have them and a density estimate otherwise.
  Every number carries a `Curated` / `Estimated` grade. Without a library it
  falls back to 20 procedurally generated parts.
- **Part outlines** — LDraw hard edges, drawn instanced. Real parts meet with no
  gap, so without them two adjacent bricks read as one solid block.
- **Thumbnails and ranked search** — every browser row shows a rendered preview,
  generated a few per frame for the rows actually on screen. Search ranks exact
  part numbers first, then prefixes, then the shortest names, so "brick" returns
  bricks rather than a thousand sticker variants.
- **PHOTO workspace** — three-point lighting with colour temperature and six
  named setups, a seamless sweep backdrop, ACES tone mapping, shadow mapping,
  lens presets by focal length, aspect ratios with composition guides, and PNG
  export up to 4K with optional alpha. The scene is pure data in `litor_photo`;
  the renderer never hears the word "preset".
- **Level of detail** — triangles are labelled body / stud / interior as the
  LDraw file is resolved, then ordered so a coarser level is simply a **shorter
  draw over the same index buffer**: no second mesh, no extra memory. Zoomed out,
  a 50,000-part model drops from 26M triangles to 2.3M and from 18 to 56 FPS.
- **Assembly** — click to drop a part onto the ground or onto whatever is under
  the cursor. Placement snaps to the build grid, collisions are rejected with a
  red ghost, and the part lands on the studs beneath it.
- **Editing** — move, rotate, recolour, delete, with full undo/redo.
- **Analysis** — total weight, centre of mass, stud connections, unsupported
  parts, support polygon, and a signed balance margin in millimetres.
- **Rendering** — one geometry buffer and one instance buffer per part, so the
  18-part demo draws in 6 calls (grid, two surface batches, two outline batches,
  overlay) and a 10,000-part model would draw in about the same number.
- **Project I/O** — save/load JSON with a schema version and designation-keyed
  parts.

## P1

What `docs` and the P1 brief call Priority A:

- **Commands** — one table behind the keyboard, the menus, the viewport's
  right-click menu and the **Cmd+K** palette. One undo history for the model
  *and* the rig, the pose and the pose library.
- **Selection** — same colour / type / both, connected (confirmed
  connections only), submodel, step, step range, visible / hidden, rigid
  body, joint branch.
- **Mirror** (X/Y/Z, copy or in place) and **Replace** — previewed as ghosts
  before Apply; mirrored parts swap for their Left/Right counterpart, and a
  replace keeps part ids and warns about connectors it loses.
- **Linked submodels** — duplicate an assembly linked; an edit to one
  instance is made to every instance as one undo; moving a whole instance
  moves only it; Release lets one go.
- **Connections and collisions** — per-pair relations with explanations;
  an oriented-box and convex-hull narrow phase; collision overlay.
- **POSE** — High / Medium / Review confidence per joint, locks and axis
  holds, pose rename / duplicate / notes / thumbnails / hover preview /
  left-right mirror, and **IK**: name a hand or a foot and drag it.
- **Large models** — Morton-clustered frustum culling of the model and of
  shadow casters (a 50,000-part close-up went from 87 ms to 3.5 ms a frame,
  `stress --closeup`), dynamic resolution, diagnostics.
- **PHOTO** — a stage of model instances with their own pose and colours,
  layouts, camera lock and shot variants; **Real Photo** (moulded-plastic
  shading, clear coat, post-processing, five presets — see
  `cargo run --release -p litor_photo --example real_photo -- out.png 640 sample`);
  batch rendering of shots with export presets and file-name templates.
- **History** — checkpoints plus deltas beside the project, any revision
  reopened as a new model, thumbnails, a session summary. Nothing is sent
  anywhere: there is no LEFA service yet.

Priority B, on top:

- **Palette** — this model's parts and colours, favourites, recent parts,
  named palettes from the selection or from any model file (an official
  set's `.ldr` becomes its palette); a warning when a colour was never made.
- **Reference images** — front / side / top / custom planes, calibrated by
  two clicks and a known length.
- **ANALYZE** — weight and centre of mass per body, a heatmap, and every
  saved pose weighed side by side.
- **PHOTO** — up to four more lights (directional, point, area; a
  background role), an HDRI environment for light, reflection and
  backdrop, depth of field from a real lens at the model's real size,
  pose-sheet / colour-variant / comparison layouts, per-instance finishes.
- **Steps** — notes and a view per step, what each step adds (highlighted
  in the viewport), thumbnails, step-range selection, build playback.

Priority C, polish:

- **Real Photo** — eleven presets (High Key, Outdoor Sun, Museum Spot,
  Night City, Vintage Film, Toy Box added) and *My looks*: keep a light,
  backdrop and finish under a name and put it on any shot.
- **Materials** — milky, opalescent and fluorescent colours read from
  `LDConfig.ldr`'s sections; luminous, speckle, fabric, milky, opal,
  fluorescent and satin shading; more per-instance finishes
  (`real_photo -- out.png 360 sample materials`).
- **Export** — 4:3, 3:4, 2:3 and 21:9 frames, 720p and print sizes, six
  more presets, kept export presets, and batches rendered in several
  outputs at once (a folder each, if wanted; `{preset}` in file names).
- **Diagnostics** — View > Diagnostics…: frame-time graph and percentiles,
  timings of analysis / rig / upload / collisions, GPU memory, a report
  to copy or save.
- **Palette** — a filter, right-click to add to or take out of any
  palette, reorder favourites, select by part or colour, rename /
  duplicate / export / import palettes.
- **Layouts** — Ring, Arc, Diagonal, Hero group, Staggered, Face-off
  (`real_photo -- out.png 360 sample layouts`).
- **IK** — pinned effectors stay put while another is dragged, Plant on
  the ground, Move by a number of studs, Shift-click a surface to reach.

Still not done: occlusion culling, `.ldr`/`.mpd` export.

## LDraw library

Optional. Without one the app runs on procedural geometry; with one it uses real
parts. Download `complete.zip` from library.ldraw.org and unpack it to
`assets/ldraw/` (or point `LITOR_LDRAW_PATH` at it, or choose it in
Preferences › Files). It is ~615 MB and deliberately not committed. It is
licensed separately, by LDraw.org: parts last edited before 2023-03-05 under
CC BY 2.0 (and CC BY 4.0 where every author agreed), later ones under
CC BY 4.0 — `CAreadme.txt` in the library says which line marks which.

## Platforms

| | |
|---|---|
| **macOS** | Supported. Developed and tested here, and in CI on `macos-latest`. |
| **Windows** | Supported. Built and tested in CI on `windows-latest`. |
| **Linux** | **Not supported.** It compiles (CI type-checks it on `ubuntu-latest`), but nobody runs it and no test does. |

What is known about Linux, for whoever tries it:

- The window is undecorated and Litor draws its own title bar, caption
  buttons and resize edges (`app/window_frame.rs`). On Wayland a client
  cannot place its own window, and moving and resizing from those edges
  depends on the compositor honouring winit's drag requests, and
  compositors differ. Unsetting `WAYLAND_DISPLAY` makes winit use X11
  (XWayland) instead; neither has been tried.
- Drawing goes through wgpu, so it needs a Vulkan (or GL) driver.
- File dialogs go through the XDG desktop portal (`xdg-desktop-portal` and
  a backend such as `-gtk` or `-kde`); without one, Open and Save do nothing.
- The clipboard (Measure's Copy, Copy viewport image, a diagnostics report)
  goes through `arboard` on X11 and `smithay-clipboard` on Wayland, both
  Rust and opened at run time; no system package is needed to build it.
  When neither can be reached, egui falls back to a clipboard private to
  the app and logs it, and Litor cannot tell.
- The LEFA token is kept in a `0600` file in Litor's settings folder
  (`$XDG_CONFIG_HOME/litor`, else `~/.config/litor`), not in a keyring.
- Shortcuts and words are written as on Windows (`Ctrl+S`, "this
  computer"), and Show in folder runs `xdg-open`.

## Sample model

The app opens with `assets/samples/voltron-21311.mpd`: set 21311-1, Voltron,
from the LDraw Official Model Repository, by Orion Pobursky, shipped unmodified
under CC BY 2.0. Its source, authors, licence and trademark notices are in
[`assets/samples/README.md`](assets/samples/README.md). `LITOR_SAMPLE` opens
another file instead.

## What this is not

The grid is the deliberate simplification. Placement is quantised to studs and
plates with quarter-turn rotations, which makes snapping and collision *exact*
rather than tolerance-based — but it only covers rectilinear parts.

Slopes, Technic, hinges and side-stud building all need the real connector
metadata described in **§7 of the architecture doc**, which is the project's
largest open risk and is not addressed here. Neither are LDraw import, POSE,
PHOTO, or joint-load analysis.

## Layout

```
apps/desktop/        egui shell, viewport, input        (litor-desktop)
crates/
  litor_model/       model graph — single source of truth
  litor_ldraw/       LDraw parser, BFC, normals, colours, connectors
  litor_parts/       catalog, procedural geometry, palette
  litor_photo/       camera, lighting, backdrop, framing — no GPU
  litor_build/       occupancy, placement, undo, analysis, project I/O
  litor_render/      wgpu instanced renderer
```

Dependencies point one way, per §15 of the doc: `litor_render` knows about
meshes, instances and flags, and nothing about connections, physics or rigging.

## Naming

Crates avoid the `LEGON` / `LEGIN` / `LEGIT` codenames from v0.1 of the
architecture doc. See §1 of v0.2 for why — trademark exposure that is much
cheaper to avoid now than to rename later.

LEGO® is a trademark of the LEGO Group, which does not sponsor, authorize or
endorse this software.

BrickLink and Studio are trademarks of their respective owners. Litor is not
affiliated with or endorsed by them.
