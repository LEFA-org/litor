# Litor user guide

Litor is a desktop app for building brick models, posing them, checking
their weight and balance, and making product photos and building
instructions. This guide describes the app as it is in this repository;
what is not built yet says so. The Korean guide ([../README.md](../README.md))
is the primary one and goes into more detail.

Shortcuts are written the Mac way. On Windows read `Ctrl` for `Cmd` and
File Explorer for Finder; the app does the same.

| | |
|---|---|
| macOS | Supported |
| Windows | Supported |
| Linux | Not supported: it compiles, but is not tested (README, "Platforms") |

## Install

**There are no installers yet** — no signed `.app`/`.dmg` and no Windows
installer. Build from source:

- Rust 1.85 or later (<https://rustup.rs>), git, and the platform's C
  toolchain (Xcode Command Line Tools on macOS, Visual Studio Build Tools
  with C++ on Windows).
- An internet connection for the first build: it fetches the dependencies
  and the design system (`ultima-egui`, from the public GitHub repository
  `officeshinyujun/ultima-rust`). No sign-in is needed.

```sh
git clone https://github.com/LEFA-org/litor.git
cd litor
cargo run --release -p litor-desktop
```

The binary is `target/release/litor`. Settings, recents, recovery copies
and logs live in `~/Library/Application Support/Litor` (macOS) or
`%APPDATA%\Litor` (Windows).

## The LDraw library

Litor draws parts from the LDraw parts library, which is not bundled.
Download `complete.zip` from <https://library.ldraw.org>, unpack it (about
600 MB; a folder `ldraw` with `parts`, `p` and `LDConfig.ldr` in it), and
choose that folder in **Preferences › Files › LDraw library › Change…**.
`LITOR_LDRAW_PATH` overrides the setting; on Windows `%USERPROFILE%\ldraw`,
`C:\LDraw` and Studio's copy are found by themselves. Without a library
Litor runs on about twenty built-in stand-in parts, and the sample model
opens as a small tower. LDraw parts are licensed by LDraw.org under CC BY 2.0
and CC BY 4.0 (`CAreadme.txt` in the library).

**Preferences › Files › Library version** says which release is in use and
where it came from: the update named by the newest release note in the
library's `models` folder (`Note2610CA.txt`), or, for a copy without notes
such as Studio's, the newest `!LDRAW_ORG … UPDATE` in the parts' headers.
**Check for update** asks LDraw.org's release list
(<https://library.ldraw.org/ptreleases>) once; Litor never asks by itself.
When there is a newer release, **Download** fetches `complete.zip` (about
130 MB) into Litor's data folder (`~/Library/Application Support/Litor/libraries`,
`%LOCALAPPDATA%\Litor\libraries`) with progress and **Cancel**, checks its
size and MD5 against the list, unpacks it within size limits and reads it,
and says how many of the open model's parts changed, were renumbered or are
gone. Nothing changes until **Use it**, which swaps the library the same way
changing the folder does; a part the new library lacks is not replaced by
another, and shows as missing from the next launch. Only a copy Litor
downloaded is replaced: with Studio's library or a folder you chose the
button reads **Download a Litor copy**, and that folder is left alone. A
failed or cancelled download deletes what it wrote and keeps the library in
use, and says why. The library before the last change is kept, and
**Previous library › Use previous library** goes back to it.

Unofficial parts go in **Preferences › Files › Extra parts folder**; they
never replace an official part. A part the library lacks is drawn as a
placeholder and keeps its part number; **Project › Missing parts…** lists
them.

Printed parts — minifig faces, printed tiles — show their print in its own
colours wherever the model is drawn: the viewport, photos and the manual's
pictures. The print keeps its colours whatever colour the part is placed in.
Prints drawn as an image (`TEXMAP`) — the library's stickers and printed
globes, a Studio part's own picture, or an image a model file lays over
the parts it places — are drawn with their image over the part's colour,
which shows through where the image is clear. An image that cannot be
found, or is not a PNG that can be read, leaves its parts in their own
colours and is named in the file's notes. The 3D model export (GLB, STL,
OBJ) does not carry the images yet.

## Open, import, save

- `.litor` is a Litor project (model, steps, rig, poses, shots, manuals).
  `.io` (Studio), `.ldr` and `.mpd` (LDraw) are imported. `.lxf`/`.lxfml`
  are not read yet.
- **File › Open…** (`Cmd+O`) opens either by extension; **File › Import ›
  Model…** (`Cmd+I`) imports; dropping a file on the window works too.
  An import shows a preview first and becomes a new project; the original
  file is never changed. **Project › Import report** says what was read.
- Studio (`.io`) files you made open, including ones saved by older
  Studio versions. Litor reads them in memory. The only `.io` Litor
  writes is the one you export (see Export), in the plain layout current
  Studio saves.
  If one still cannot be read, open it in a current version of Studio and
  save it again, or export it as LDraw (File > Export As) and open that.
- **Save** (`Cmd+S`) keeps the previous version beside the file as a hidden
  `.<name>.litor.bak`. **File › Save revision** adds a note to the build
  log; **Project › History…** lists revisions.
- **Autosave** (Preferences › Files; on, every 5 minutes) writes a recovery
  copy only, never over your file. After a session that did not end
  cleanly, Home shows **Unsaved work from your last session** with
  **Restore** (opens it unsaved) and **Discard** (sets it aside; the last
  few are kept, see **Recovery copies kept**).
- A project that will not open offers **Open the backup** or **Open the
  autosave** when it has one; both open unsaved.
- After a crash a notice offers **Open crash log**. **View › Diagnostics… ›
  Export logs…** makes one file to attach to a report, with paths and
  sign-in details taken out.

## The five workspaces

Chosen in the rail on the left (`Cmd+1` … `Cmd+5`). `F1` lists every key,
`Cmd+K` is the command palette, `Tab` moves keyboard focus.

- **Build** — find parts in the Parts tab (`Cmd+F`) and click to place them,
  or drag a tile onto the model (let go elsewhere, or `Esc`, and nothing is
  placed). The select over the grid holds a category tree — Bricks, Plates,
  Technic › Beams, Gears…, Minifig › Heads, Torsos… — that the search keeps
  to; **Sort** lists by relevance, number, name or size; **Only parts made in
  <colour>** keeps to what the colour list says was made in the colour in hand
  (parts it says nothing about stay, marked);
  select, move, rotate (`R`), colour, delete; lock parts; steps in the
  bottom panel; submodels in Structure. `F` frames the selection, `Shift+F`
  everything; **View › Orthographic view** draws without perspective.
  **How parts are drawn** — the **Display** button at the viewport's top
  right, the **View** menu or a key: **Shaded** `S` (the default), **Shaded +
  edges** `E`, **Wireframe** `W` (outlines only, so you see through every
  part) and **X-ray** `X` (parts see-through, the selected part stays solid).
  It changes how the model is looked at, not how it is picked or edited, and
  Preferences remembers it. In Shaded the outlines follow View › Edges;
  PHOTO always draws shaded.
  **File › Save viewport image…** (`Shift+Cmd+E`, the camera button at the
  viewport's top right, or the command palette) saves the view as it stands
  as a PNG — or WebP if the name ends in `.webp` — without going through
  PHOTO, in the display style chosen. Pick **Viewport size**, **1080p**, **4K**
  or **Custom** (width × height in pixels), and whether to keep the
  background clear, the grid and the selection's highlight. A size the
  graphics card cannot draw is refused with the reason and the largest size
  of that shape. **Copy image** beside Save (also **File › Copy viewport
  image**) draws the same picture and puts it on the system clipboard
  instead, ready to paste into a chat, a document or an image editor. The
  clipboard takes at most 4096 pixels on a side, so a larger size is drawn
  at that limit in the same shape, and the status line says so. Litor can
  hand the picture over but cannot see whether the system took it; if a
  paste comes up empty, use Save as…. In PHOTO, use Take photo.
  The arrow keys nudge the whole selection the way the screen faces.
  **Technic joints:** a pin brought to a hole goes in by one half, its
  collar flush on the face the pointer came from and the rest standing out
  of it — a 3L pin by its short side, the long one out for two more beams. A
  beam brought over a standing pin takes it through the hole under the
  pointer and sits flush on the collar or the beam below; two pins a hole
  spacing apart go through both. Turned onto a pin sticking out sideways, a
  beam keeps as much of how it was held as it can and lies down rather than
  standing up into the air. An axle goes in from the pointer's side until
  its far end is flush with the hole's far face (in the middle of a hole
  deeper than it is long); a bush, a gear or a beam goes onto an axle where
  the pointer is along it, on the half-stud lattice, and along to the
  nearest place it fits when something is there. `←`/`→` slide it half a
  stud along the axle, before the click and after it with that one part
  selected (`→` is towards the right of the screen, up it for an axle seen
  standing). The chip by the pointer names the joint: "Pin into pin hole",
  "Axle into axle hole · Left and Right slide it". A slide once placed draws
  the axis line a nudge does, its chip reading "+0.5 studs · along the
  axle", and with such a part selected the key card lists Left / Right.
  `Option`-drag (`Alt` on Windows) drags a copy; `Shift` while dragging
  moves a single LDU. **Paste here** (`Shift`+`Cmd`+`V`, or on the viewport's
  right-click menu) puts what was copied where the pointer is, seated as a
  part being placed would be — a beam with a pin in it goes by the pin into
  the hole pointed at — in one undo step.
  A seat is refused under Prevent only where the parts themselves would
  meet, not where their boxes overlap: a wheel's rim round the beam its hub
  sits on is not in the way. A pin held so it could only go in from the far
  face turns to go in from the face pointed at; a part with nothing facing
  the pointer is put on the surface there rather than on the studs on top.
  A part whose connectors are off whole LDU goes exactly onto its joint.
  With Rotate in hand, type an angle in the box by the ring and press `Enter`.
  **Turn about** in the inspector chooses X, Y, Z or **Screen**, of the world
  or of the part; `R`, the ring, the typed angle and the ±90° buttons all turn
  about the one chosen. **Screen** is the line of sight, so a part turns as a
  picture on the screen does, clockwise for a positive turn; looking squarely
  down a world axis, it snaps to it and a quarter turn stays on the grid.
  A part hanging on one pin or axle line — a beam on a pin, a beam on an
  axle through its round hole — turns about that line without picking it:
  the ring sits on the joint, and `R`, a typed angle and the ring all turn
  about it, freely, snapping to Rotate's step. What is held rigidly to it
  turns with it (an axle keyed into the beam's axle hole turns with the
  beam); the joint's own overlap never refuses the turn, and the parts stay
  joined. **Pivot › Part centre** turns about the part instead.
  **Guides:** a turn (the ring, `R`, a typed angle) draws a dial on the
  ring — ticks at the step, the arc from where it started — and says the
  angle ("+45°"), what it is about ("about the pin") and, for one part about
  a world axis, how it stands to the grid. A move (a gizmo arrow, an
  `Option`-drag copy, the arrows, `Shift`+Up/Down) draws its axis through the
  part with ticks at the step and says how far ("+2 studs · 16 mm", in your
  length unit too); a key's guide stays about a second after the last press.
  **Key hints:** with Move or Rotate in hand a translucent card in the
  viewport's bottom-left corner (bottom-right when the gizmo reaches there)
  lists the keys that apply now, as Preferences binds them; its × hides it
  and **Preferences › Build › Show key hints** brings it back.
  **Custom steps:** Move's **Step** menu has the presets (0.25–8 studs
  across; 1 plate or 1 brick up) and a **Custom…** box for each — studs
  across, LDU up, or any length with `st`, `pl`, `ldu` or `mm` after it,
  from 1 LDU. Rotate's step track ends in **Custom…**: an angle from 0.1°
  to 180° that the ring snaps to and `R` turns by. The arrows, the gizmo and
  `Option`-drag all step by them, and Preferences keeps them.
  **Measure** (`M`, the ruler in the tool strip, or "Measure" in the
  palette): click two points on parts for a dimension line and the distance
  in your length unit and in studs ("48 mm · 6 studs"; plates when it is
  mostly up and down), with X, Y and Z in the bar. A click takes the
  nearest connector, then the nearest corner, then the surface point, and
  the chip by the pointer says which; `Alt`-click skips the snapping.
  `Shift`-click chains on from the last point. Nothing is saved: `Esc`
  clears, **Keep** pins a measurement for the session, **Copy** puts the
  reading on the clipboard. With nothing picked the bar reads the
  selection's size.
  **Assistant** (`Cmd+J`, Edit › **Assistant**, the palette, or right-click
  a selection): type what should be better — "make this sturdier", "find
  the weak spots", "use fewer part types", "use more common parts", "fix
  problems", "explain this", in English or Korean — or press an example
  chip. It needs no key and no network: the request is read by word lists,
  the model is searched on this computer, and nothing is sent anywhere.
  What comes back is a list of **proposals**, each with the reason, the
  numbers behind it (connectors across the weak join before and after, what
  that join is *estimated* to hold, the load on it), and its changes, each
  with a tick. Every change was checked against the model as it is: the
  part and its colour exist, it seats on the connectors the proposal names,
  nothing is in the way (the face-level check), every connector the old
  part used is kept, and the build order still holds it. **A change that
  fails a check is greyed with the reason and cannot be ticked.** The
  viewport previews what the ticked changes would do (new parts as ghosts,
  parts that go in red). Nothing changes until **Apply selected**, which
  applies the ticked changes as one edit — one **Undo** takes all of it
  back, and a toast offers it. Weak spots it looks for: parts that only
  rest on others, parts hung by one stud or one pin, cantilevers, joints
  loaded past 60% of what that kind of joint is estimated to hold, two
  parts on a single pin, two groups joined by a stud or two, and a centre
  of mass outside the support. Reinforcements are found with the connection
  engine: a plate or tile over free studs on both sides, a second pin in a
  free hole, a friction pin for a plain one, a longer part. The numbers are
  estimates from a rough table — not a strength test. "No weak spots found
  with these checks" means the checks found none, not that the model is
  strong. *Common parts* is a stand-in for cost (no prices are used).
  Design note: `docs/ai-assistant.md`.
  **Bending hoses:** double-click a hose (or **Shape › Bend** in the
  inspector, or "Edit flexible shape" in the palette) and a handle sits on
  each end. Drag one: over a connector its end fits — a pin hole, an axle
  hole, a stud — it plugs in; elsewhere it follows the pointer, and the
  other end stays put. The body is worked out again between the ends at the
  same length, with the same segments; an end pulled past the hose's reach
  stops there and the status line says so. The arrow keys turn the end you
  last took hold of (`Shift` finer). Each drag or key is one undo; `Esc`
  during a drag puts the hose back, and `Esc` again ends bending. The body
  honours the collision setting, except against what its ends plug into.
  Between the ends, its control points show as small balls — an LSynth
  hose's own, or for a hose with none, one offered every four studs or so.
  Drag one and the hose flexes through every point at the same length;
  click one to pick it and drag its X/Y/Z arrows or the squares between
  them to keep it to an axis or a plane. `Option`-click the centre line to
  add a point there; `Delete` removes the picked point (not the hose); `L`,
  or the lock beside a point, locks it — dark grey, it stays put when an
  end moves, while the unlocked points between that end and it follow
  along. Each drag, add, delete or lock is one undo, and double-clicking the
  hose again ends bending. An exported LDraw file has the new shape, and an
  LSynth hose writes every control point, middle ones too; a plain run of
  segments keeps its points (and locks) in the project only. Bands, chains
  and treads follow what they go round and are not bent here.
- **Pose** — **Run auto rig** finds the joints, each with a confidence;
  turn joints or drag a hand or foot; save poses. A pose never edits the
  model. A ball in its socket, a clip on a bar (or a bar in a hole), a
  hinge, a turntable, a pin or an axle in a round hole and a click rotation
  disk all become joints. Where the connectors say where the ball, the bar
  or the hinge line is, the joint turns about exactly that, and its
  confidence says so; a part held by two pins side by side, or by studs as
  well, does not turn, and the rig shows it as one piece. A joint that is
  still missing, or should not be there, is put right in the Joint dock.
- **Analyze** — connections, collisions, weight, centre of mass, ground
  contact, stability, each with its result in words. Weights are estimates
  where nothing was measured: a reference, not a promise.
- **Photo** — shots (camera, light, backdrop, pose), **Take photo**, and the
  render queue for many shots at once. A shot's menu › **Make hero shot**
  marks the one picture that stands for the project (a star in the list);
  Add to LEFA ticks it to start with and, sent to the project cover, puts it
  first, so it becomes the cover.
  In the **Look** tab, **Floor reflection** (a slider, off at 0) has the
  floor mirror the model faintly, fading with height and with distance from
  it — in PHOTO's viewport and in the photograph, with or without Real Photo;
  a transparent backdrop has no floor, so no reflection. **Stud logo**
  puts a small ring with an L on top of every stud, drawn in the part's own
  colour a little deeper or lighter. It is Litor's own mark: the LDraw
  library's stud logo is a toy maker's trademark and is not used. Both are
  off by default, cost nothing while off, are kept with the shot and the
  project, and a photograph taken with them off is the same as before.
- **Manual** — **Create from steps** lays the build out as pages; edit
  pictures, part lists, arrows and text; review changes when the model moves
  on. **Page setup › New parts › Lifted out, with an arrow** draws what each
  step adds a little off the model, the way it goes on — up off studs, out
  of the hole a pin or axle goes into — with an arrow into its place, on
  the page, in Preview and in the export. A step block's own **Show new
  parts lifted out** switch overrides it for that step, and under it each
  part can be kept in place, flipped or given its own distance. A lifted
  part or arrow that runs off its picture is listed under Look at.
  Axles, straight beams, plain bars, hoses and flexible axles carry their
  length in a circle at their tile's corner — "5" by an axle 5 — in the
  parts boxes and the parts list, as official manuals print it; the name
  gives the length and the part's own geometry has to agree. Bent and
  shaped beams, bricks, chains and bands carry none. **Page setup › Part
  lengths** turns it off. The **Ruler** tool puts down a ruler at actual
  size, 8 mm a stud, 1 to 32 studs long (drag its side or set its length),
  for laying a part on the printed page: it measures true when the PDF is
  printed at 100% ("Actual size", not "Fit to page"). Exported as PNG
  pages, the export lists a Look at by each ruler, since not every program
  prints a PNG at its own resolution.
  **Review.** In Steps and Pages, **Review** at the top of the right dock
  (or **Review instruction steps** in the command palette) looks at the
  order and size of the steps and at the pages, and lists up to eight
  suggestions, best first. Each has a plain-language reason with the numbers
  it was found from, what it would change (which parts go to which step; **Show
  parts** selects them in the viewport), **Apply** and **Ignore**, and
  **Apply all safe ones**. Nothing changes until you click. The checks:
  parts built before what they rest on (the support is pulled up, or the
  part waits for it; pieces built in hand are left alone), a way on blocked
  by parts built earlier (**Estimated** — from boxes, so never in "all safe
  ones"), a large flat base built late, steps with more than 12 parts, runs
  of one-part steps that sit together, rigid sub-assemblies of six or more
  parts built in scattered steps, and pages that cut a step's parts box
  or picture short or let text run out of its box. An applied suggestion
  changes only which step each part is in — parts, positions and
  connections are untouched — brings the pages along when the document is
  current, and is one undo, also from the toast that says what was done.
  With nothing to find it says "No problems found with these checks."
  **Paper and pages by hand.** Page setup › **Size** is A4, A3, A5, B5,
  Letter, Legal, Tabloid, Square or **Custom** (width × height typed in mm
  or inches, 50 to 1000 mm a side), portrait or landscape, with one margin
  or a margin for each side; the document bar's page-size menu offers the
  standard sheets too. Files made before keep their A4 or Letter and one
  margin. With nothing selected on a page the right dock has **Paper
  colour** (eight pale tints and white, or one colour for every page),
  **Snap to grid** (2.5, 5, 10 or 20 mm from the margins), **Text box** and
  **Image…** to add, and **Reset page to auto layout**, which puts the
  page's colour, moved or hidden pieces and step blocks back as the
  template made them and leaves what you added. Select a step block and
  **Arrange › Move** picks its number, parts box or picture to drag and
  resize on its own inside the block, snapping to the margins and the grid;
  or click the piece on the page itself (it outlines as the pointer passes
  over it), and `Esc` goes back to the block, a second `Esc` lets go of it.
  **Shown on the page** in the same dock leaves off, for that step only,
  its **step number**, its **new parts** box or its **step picture**, and
  under **Parts box** a tick per part takes one part out of that step's box;
  the model is not touched, and the page, Preview, PDF, PNG, print and the
  checks all leave it off. **Back to automatic** puts the pieces back and
  shows everything again. Any other block moves up or down the stack with
  **Order**. All of it is one undo each, is saved with the project, and is
  what Preview, PDF, PNG and the checks read.

### Mouse and appearance

The camera in every workspace turns, slides and dollies by the mouse scheme
chosen in **Preferences › Controls**, which also shows what each button does
under it. The viewport's mouse hints (**View › Mouse hints**) and the `F1`
window follow the choice.

| Scheme | Orbit | Pan | Zoom |
|---|---|---|---|
| Litor (default) | Right button; outside Build the left button too | Middle button, or `Shift` + right button | Wheel |
| Studio-like | Right button | Middle button, or `Cmd` + right button | Wheel |
| Blender-like | Middle button | `Shift` + middle button | Wheel, or `Cmd` + middle button |
| Trackpad | Right button (a two-finger click), or `Cmd` + left drag; outside Build the left button too | Two-finger scroll | Pinch |

In every scheme a click on a part selects it, the left drag in Build's
select tools draws a box, and a gizmo handle or the end of a hose being bent
takes the left drag before the camera does. A pinch zooms in all of them.

**Preferences › Controls › Orbit style** says what an orbit drag does, under
whichever scheme is chosen.

- **Free tumble** (the default) turns the model any way you drag it: over the
  top, underneath, upside down, with no pole to stop at. Hold `Opt` (`Alt`
  elsewhere) while dragging the orbit drag to **roll** the picture about the
  line of sight. A rolled view shows a **Level the horizon** button at the
  viewport's top right; **View › Level the horizon** does the same, easing
  upright and keeping the side you are looking from. **Reset view** stands
  it upright too.
- **Turntable** is what Litor always did: about the vertical, the view
  stopping just short of straight above or below, so the baseplate stays
  flat. Switching to it from a free view settles upright smoothly rather than
  jumping.

PHOTO always uses the turntable, whichever is chosen: a shot and an
instruction view are saved as a yaw and a pitch, so what the viewport shows
is what the picture will be.

**Preferences › General › Appearance** is Dark, Light or System (follow the
machine). It starts dark, and the choice is remembered. The light theme
changes the panels and the 3D view's ground, grid and marks together; photos
and instruction pages are drawn the same in both, since they are what is
exported and printed.

## Export

Exporting writes files on this computer and uploads nothing.

- **File › Export…**: LDraw model (`.ldr`), LDraw multi-part model
  (`.mpd`), a Studio file (`.io`), a `.litor` copy, and saved shots via the
  render queue. Rig, poses and shots are not part of LDraw or Studio files.
  A viewer package is not built yet.
- **Studio file (.io)**: for opening in Studio, saved as a current Studio
  file — a plain ZIP holding `model.ldr` (the whole model as an LDraw MPD:
  submodels, steps, LDraw colour codes), `thumbnail.png`,
  `errorPartList.err` and `.info`, with the custom parts the model carries
  under `CustomParts/parts` and `CustomParts/p` and their texture images
  under `CustomParts/parts/textures`. Studio's own extra entries
  (`modelv2.ldr`, `model2.ldr`, `model.ins`) are left out; Studio makes
  them when it saves the file again. The next Studio file starts in the
  folder the last one went to.
- **Parts lists** (also in Export…): one line per part and colour with the
  quantity, for the whole model, the selection or the current submodel — the
  same count Get parts on LEFA sends. Custom parts the model file carries and
  parts missing from the library are included and marked, never dropped.
  - **Parts list CSV**: columns Part, Colour code, Colour, Quantity,
    Description; UTF-8 with a byte-order mark so Excel on Windows reads it
    right, quoted per RFC 4180.
  - **BrickLink XML**: a Wanted List to upload under Wanted List › Upload.
    Part numbers use the library's `Bricklink` keywords (`3070b` → `3070`);
    a plain number without one is taken as the same on BrickLink. Colours are
    mapped with BrickLink Studio's colour table when Studio is installed;
    without it no colour is guessed. Lines that are not certain carry a
    remark saying what to check, and the dialog says how many there are.
    Nothing is fetched from the internet.
- **Photos**: PNG or WebP, sizes from 720p to 4K and print, transparent
  background, from PHOTO's Output tab. **Take photo** renders in the
  background on a GPU device of its own, with its progress and **Cancel** in
  the footer; a size the graphics card or memory cannot take is refused
  before it starts, with the largest size that will work.
- **Animations**: PHOTO's **Animation** tab, with the shot's camera, light,
  backdrop and look. **Turntable** goes once round the shot's target at its
  height and distance (2–20 s, looping without a seam); **Build up** shows
  the model's steps one by one under a still camera (frames per step, new
  parts appear or drop in, a hold at the end; steps without parts are
  skipped). 10–30 fps. **GIF** at 480 / 720 / 1080 wide, looping for ever,
  one palette for the whole file and only what changed written after the
  first frame — warned about before it starts when it would pass 50 MB.
  **PNG frames** at a photo size, numbered `name_0001.png` on, into a folder
  of their own. A transparent backdrop stays soft-edged in PNG frames; a
  GIF has one see-through colour, so its edges are hard. The slider under
  Preview (and Play) shows any frame in the viewport before rendering. It
  renders like Take photo: in the background with the frame, the time left
  and **Cancel**, written beside its name and moved into place only when
  done, then the file's size and **Open folder**. Defaults (Turntable, 6 s,
  15 fps, 720 wide GIF) are two clicks: the tab, then **Render GIF**. No
  MP4 yet: a bundled H.264 encoder carries patent fees; the operating
  system's own encoder is the plan.
- **Manual**: in a document, **Export…** — PDF or PNG pages, all / a range /
  a section, print (300 dpi), screen (150 dpi) or **Custom** (72 to 600 dpi,
  written into a PNG so it prints at its paper's size; a very large sheet is
  drawn finer than a page of about 110 million pixels allows, and the dialog
  says how many pixels a page is), a credit line. Problems that block export
  are listed first.

## LEFA

Optional; Litor works fully without an account and sends nothing until you
connect.

- **Connect**: **Connect LEFA** in the top bar — approve Litor in the browser,
  or paste a personal access token from LEFA › Settings › Connections. The
  token is kept in the Keychain / Credential Manager, never in a project.
- **Link**: **Share › Link to LEFA…** creates a private LEFA project for the
  model or links an existing one. Linking publishes nothing.
- **Sync vs publish**: **Sync changes…** uploads saved revisions as private
  versions; only you see them. **Publish version…** chooses the version
  everyone sees. Auto-sync on save is in Preferences › Account & LEFA. When
  both sides changed, Litor never merges: Keep both, Use the LEFA version,
  Upload local as a new revision, or Decide later.
- **Home › LEFA** lists your projects; **Download & open** brings one here.
- **Feedback**: the rail's Feedback button opens LEFA comments on this
  model; comments on a part are pins on it. Reply, resolve, reopen.
- **Photos and manual**: **Add to LEFA…** in PHOTO and in the manual's export
  dialog (one PDF per project, up to 50 MB). Shown once a version is
  published.
- **Get parts**: Parts tab › `⋯` › **Get parts on LEFA…** sends the model's
  parts to LEFA to check what you own, get a quote and order.

## Troubleshooting

- *Build cannot fetch ultima-rust*: the repository is public; check the
  internet connection and that git can reach GitHub (see Install).
- *Only a few parts / the sample is a tower*: no LDraw library found; check
  Preferences › Files.
- *Some parts are placeholders*: the library lacks them; see Project ›
  Missing parts…, use a newer complete.zip or the extra parts folder.
- *An `.io` will not open* ("This Studio file could not be read"): open
  it in a current version of Studio and save it again, or export it as
  LDraw (File > Export As).
- *Lost work*: Home's recovery card; the hidden `.<name>.litor.bak` beside
  the file; older recovery copies in the support folder's `recovery`.
- *LEFA refused the saved token*: Share › Reconnect to LEFA….
- *The viewport is slow on a very large model*: Preferences › Viewport ›
  Performance. Turning off **Smooth edges** makes outlines a little jagged
  and frames 10–15% faster; photos and manual pictures stay smooth.
- *"The graphics card was reset while rendering"*: the render's own device
  was lost (a driver reset); Litor has started a new one and the window was
  not affected. Take the photo again.

## Notices

BrickLink and Studio are trademarks of their respective owners. Litor is not
affiliated with or endorsed by them.
