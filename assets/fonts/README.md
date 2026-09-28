# Fonts

`WantedSansVariable.ttf` — Wanted Sans, © 2024 Wanted Lab, Inc., under the SIL
Open Font License 1.1, which permits bundling it inside an application.

The variable face, with one axis: `wght`, 400 to 1000. The design the UI is
drawn from uses a single weight (500) at three sizes and gets its hierarchy
from size and colour instead — but 500 is *not* this file's default, so
`theme.rs` sets the axis explicitly. Taken as it comes, the face renders at
400 and nothing says so.

It carries Latin and Hangul, which is why the part search box can be typed
into in Korean: egui draws a character it has no glyph for as an empty box,
and the fallback that used to cover this was the emoji subset, which has no
Hangul.
