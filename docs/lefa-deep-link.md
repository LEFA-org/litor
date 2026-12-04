# Opening a LEFA project from the web: `litor://`

A button on a LEFA project page ("Open in Litor") hands Litor an address. Litor
opens that project, at that revision, and can select a part in it. This is the
engineering note; the user's side is in `docs/user/lefa.md`.

## The address

```
litor://lefa/open?project=<UUID>&revision=<n>[&part=<LDraw part>][&color=<LDraw colour>][&bl_part=<BrickLink part>]
```

| key | value | notes |
|---|---|---|
| `project` | a UUID (any case; read as lower case) | required |
| `revision` | a positive integer, up to 9 digits | required |
| `part` | `[A-Za-z0-9._-]`, 1 to 32 characters | an LDraw part number (`3001`, `3070b`); a `.dat` suffix is fine |
| `color` | 0 to 65535 | an LDraw colour code, narrows `part` (or `bl_part`) |
| `bl_part` | same characters as `part` | a BrickLink number, tried through `litor_parts::bricklink` when `part` is absent or finds nothing in the model |

Parsed by `litor_lefa::DeepLink::parse` (`crates/litor_lefa/src/deep_link.rs`),
a pure function with its tests beside it.

### Rules

- The scheme is `litor` (any case), the host `lefa`, the path `/open`; anything
  else is not ours. A `#fragment` is dropped.
- A known key more than once, a value of the wrong shape, a broken `%` escape,
  or a link over 2048 characters is an error and **nothing is opened**. Values
  are percent-decoded strictly, then checked, so `%2F` is a slash and is refused.
- Keys that are not in the table are ignored, so LEFA can add to the link and an
  older Litor still opens it.
- **No server in the address.** The LEFA used is always the one the person is
  signed in to (`LEFA_URL` / Preferences). A link that named a server could point
  Litor, and its token, at a lookalike.
- **No file path, and no act.** A link opens and selects. It never saves, syncs,
  publishes or deletes, and it never opens a path it was given.

## What Litor does with one

`LitorApp::open_deep_link` (`apps/desktop/src/app/lefa/deep_link.rs`), once a
frame after the OS delivered it:

1. Not signed in: open the Connect dialog and remember the one link (a newer
   link replaces it). Connected: carry on. Closing the dialog unconnected drops
   the link with a word.
2. `GET /projects/:id`. **404 means "not this account's"** (the API never says
   403): nothing is opened, and the status line names the signed-in `@handle`.
   A `revision` above the project's newest is refused the same way.
3. Find the copy on this machine in the link index (`lefa-links.json`, one file
   per project: the last saved or opened). Then:
   - copy whose base revision equals `revision`: open it (`guard(Pending::Open)`,
     so unsaved edits are asked about first, and an already-open document is
     not reopened);
   - copy at another revision: a question, **Open my file** or **Open v{N} as a
     new file (restore)**. Nothing is chosen for the person;
   - no copy: the existing Download & open dialog for revision N, which asks
     before downloading.
4. **Restore** (the account's choice A): downloads revision N to a new file
   (`<title> (vN).litor`, never overwriting) and links it with
   `base_revision = the server's newest number` and no last-synced hash. The
   file shows as "local changes", and the next Sync uploads it as a new revision
   on top of the newest instead of being refused as `base_conflict`.
5. With `part` / `bl_part` (and `color`): after the file is open, every
   instance of that part (and colour) is selected, the camera frames them once
   the viewport has settled (the load's own "frame the whole model" would
   otherwise run over it), and the status line says `12 × 3001 · Red selected`.
   Zero matches say `That version has no such part (3001 · Red).` and select
   nothing.

## Telling LEFA that this Litor can receive links (`open_from_web`)

LEFA shows the button only for accounts with a Litor that advertised the
feature, so a button never opens nothing.

- The sign-in exchange body: `POST /connect/exchange` carries
  `"client": {"name": "litor", "version": "<crate version>", "features": ["open_from_web"]}`.
- Every request that carries the token also carries
  `X-Litor-Features: open_from_web`, so a token pasted in by hand and a connection
  made before this existed are covered. The header is omitted when the list is
  empty.
- **One function decides**: `litor_lefa::deep_link::build_receives_links()`.
  Today it is `cfg!(target_os = "macos")`; other OSes send `"features": []` and no
  header. When Windows or Linux can receive links, change that one line.

## How the address reaches the app

Every way ends in `links::Inbox::push` (`apps/desktop/src/links.rs`); the app
reads the inbox at the start of each frame.

| OS | status | how |
|---|---|---|
| macOS | **built** | The bundle declares `litor` in `CFBundleURLTypes` (`scripts/install-local.sh` writes it and runs `lsregister -f`). The system sends a **GetURL Apple Event** to the running app, or launches it with one. `apps/desktop/src/macos/url.rs` registers a handler with `NSAppleEventManager` before the event loop starts and again on `NSApplicationWillFinishLaunchingNotification`, and pushes the address. |
| all | **built** | A first command-line argument starting with `litor://` is pushed at start (`main.rs`). This is how Windows and Linux deliver it, and what `litor 'litor://…'` does by hand. |
| Windows | **not built** | Needs the installer to write `HKCU\Software\Classes\litor` (`URL Protocol`, `shell\open\command` = `"…\litor.exe" "%1"`) **and** a single instance (below). |
| Linux | **not built** | Needs a `.desktop` file with `MimeType=x-scheme-handler/litor;` and `Exec=litor %u`, registered with `xdg-mime`, **and** a single instance (below). |

`install-local.sh`'s launcher ends in `exec "$binary"`, so the process Launch
Services started is the one that becomes Litor, and the GetURL event it was sent
reaches it. (Checked by reading the script; a person confirms it on a Mac, below.)

### Single instance, for Windows and Linux (designed, not built)

On those systems each address starts a **new process**. Before they advertise
`open_from_web`, `main` must find the running Litor, hand it the address and
exit. `links::SingleInstance::claim(link) -> Claim` is the seam: `Primary`
carries on, `Forwarded` means another Litor took the address. Today's
implementation, `EveryLaunchIsPrimary`, always says `Primary`, which is right for
the Mac (the system forwards). A real one needs a per-user local socket (a named
pipe on Windows, a Unix socket under `$XDG_RUNTIME_DIR` on Linux) that the first
process listens on, pushing what it receives into `Inbox::global()`, and that a
second process writes the address to. Nothing in the link handling changes.

### What remains for Windows and Linux packaging

- An installer (none exists in this repository yet) that registers the scheme.
- The single-instance socket above, and a test that two launches end in one app
  with two links handled.
- Widen `build_receives_links()`.
- A real-machine check, as the Mac's below.

## Tests

- `crates/litor_lefa/src/deep_link.rs`: the address rules.
- `crates/litor_lefa/tests/api.rs`: the exchange body and the features header.
- `apps/desktop/src/links.rs`: the inbox, and which launch argument counts.
- `apps/desktop/tests/deep_link_ui.rs`: the whole app against a stand-in LEFA
  (signed out then resumed, another account, copy here, no copy, another
  revision, restore, unsaved edits, selecting, garbage, a newer link replacing an
  older one).

The OS handing the address over is not in the automatic tests.

## Checking by hand on a Mac

1. `scripts/install-local.sh`, then quit Litor. Confirm the plist:
   `plutil -p /Applications/Litor.app/Contents/Info.plist | grep -A6 CFBundleURLTypes`.
2. **Not running**: `open "litor://lefa/open?project=<uuid of one of yours>&revision=1"`.
   Litor starts (after its build, so up to a minute), signs in from the saved
   token, and opens the project or asks which file.
3. **Running**: leave Litor open and run the same `open` again with another
   revision or `&part=3001&color=4`. Litor comes to the front; nothing else
   about the open document changes without a question.
4. **Signed out**, then a link: the Connect dialog opens, and connecting carries
   the link on.
5. A project of another account: it is not opened and the status line names your
   `@handle`.
6. A broken link (`revision=0`): one calm line, nothing opened.
7. In LEFA, after connecting a Mac for the first time, confirm the "Open in
   Litor" button appears for that account (`open_from_web` was sent).
