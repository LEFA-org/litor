# Sample models

`voltron-21311.mpd` — the model the app opens with, and what the import path
is measured against. It is set 21311-1, Voltron, from the LDraw Official Model
Repository: an LDraw multi-part file of 2,317 parts in 761 steps, 115
submodels, 227 distinct parts, every one placed off the stud lattice. It
carries seven parts of its own that no official library had when it was
published, with the subparts and the primitive they use: sixteen part files.

## Source

- Set page: <https://library.ldraw.org/omr/sets/1188>
- File: <https://library.ldraw.org/media/omr_models/1471/21311-1.mpd>
- SHA-256: `1bf6baa527e601d57a2eb5e93ba66d24c96d7c6834af3ae65eab99f0f8915338`

## Authors

- Model: Orion Pobursky
- Part files it carries: Gerald Lasser, Magnus Forsberg, Max Martin Richter,
  Owen Burgoyne and Philippe Hurbain

Each section of the file names its author in its own `0 Author:` line.

## Licence

Every section of the file says:

    0 !LICENSE Redistributable under CCAL version 2.0 : see CAreadme.txt

which LDraw.org's `CAreadme.txt` says is to be read as the Creative Commons
Attribution 2.0 licence (CC BY 2.0):
<https://creativecommons.org/licenses/by/2.0/>. Both files are here beside it:
`CAreadme.txt`, LDraw.org's summary, and `CAlicense.txt`, the CC BY 2.0 legal
code, each copied unchanged from the LDraw parts library.

## Not modified

The file is shipped exactly as the repository publishes it, byte for byte (the
SHA-256 above). What the app shows is its own reading of it: the main model,
which the file calls `21311 - main.ldr`, is shown as "Voltron"; the file
itself is not changed.

## Trademarks

LEGO is a trademark of the LEGO Group, which does not sponsor, authorize or
endorse this project. Voltron is a trademark of World Events Productions.
Neither is affiliated with Litor.

## Another model for a session

Replace it for a session without touching the repo:

    LITOR_SAMPLE=/path/to/other.io cargo run --release -p litor-desktop

Anything unreadable falls back to the procedural tower and says why.
