# Sample models

`gao-icarus.io` — the model the app opens with, and what the import path is
measured against. A Studio `.io` file: 2,671 part references, 19 steps, 40
submodels, 185 distinct parts, 60.6% of its rotations off the lattice.

Supplied by the project owner. It is a MOC, not an official LEGO set, so before
this repository is published somewhere public the builder's permission is the
thing to settle — the code has no such question, a shipped model does.

Replace it for a session without touching the repo:

    LITOR_SAMPLE=/path/to/other.io cargo run --release -p litor-desktop

Anything unreadable falls back to the procedural tower and says why.
