<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Third-party code

## femtovg 0.27.0 (MIT OR Apache-2.0), patched

`femtovg/` is the crates.io release of [femtovg](https://github.com/femtovg/femtovg) 0.27.0, Slint's OpenGL
renderer, with `femtovg-0.27.0-rotation.patch` applied (the patch is kept next to it, so the change is easy to
read and to re-apply on a newer release). The workspace uses it through `[patch.crates-io]` in `Cargo.toml`.

Why: the device's panel is mounted sideways, so the whole UI is drawn rotated by 270 degrees. Upstream femtovg
draws text through its glyph atlas only when the transform is a uniform scale plus a translation; under a
rotation it falls back to filled paths, which on this GPU come out blurred and slow, and glyphs above 92 px
never use the atlas. The patch:

- treats a rotation by a right angle with unit scale like a translation (the atlas is used, glyphs stay crisp);
- raises the atlas' largest glyph size from 92 to 160 px (the clock on the home screen).

Licence: femtovg's own (`femtovg/LICENSE-MIT`, `femtovg/LICENSE-APACHE`); the patch is under the same terms.
Proposing it upstream is planned.

## i-slint-core 1.18.1 (GPL-3.0-only, one of its three licences), patched

`i-slint-core/` is the crates.io release of [Slint](https://github.com/slint-ui/slint)'s core 1.18.1 (without its
`Cargo.lock`), with `i-slint-core-1.18.1-text-redraw.patch` applied: two reads in `draw_text`
(`textlayout/sharedparley.rs`), marked `PATCH (home-companion, …)`. Used through `[patch.crates-io]` as femtovg.

Why: with the software renderer the clock on the home stopped at an old minute after half an hour or so. That
renderer draws again only what changed, and learnt that a text had changed only from its entry in Slint's cache of
shaped texts. Past 1024 texts shaped (the home's widget turns every 20 seconds) the cache drops the entries not just
drawn, the clock's among them; measuring a text on one line after it was drawn wrapped drops its entry too. From then
on a new text of the same size was not drawn until something else drew that place again. The patch reads the text (and
the colour of its links) while drawing, so the renderer depends on them by itself. The tests are in
`crates/home-companion/src/ui/platform_fb.rs`.

The GPU renderer (femtovg) draws the whole screen at every frame, so its clock was never affected; what it keeps as a
picture between frames (rounded clips, half transparent groups) had the same gap, by reading its code, and the patch
closes it there too.

Known upstream as [slint#14435](https://github.com/slint-ui/slint/issues/14435) and fixed in another way (the cache
keeps the emptied entries) by [#14543](https://github.com/slint-ui/slint/pull/14543), in **Slint 1.19.0**: remove this
copy, its patch and the line in `Cargo.toml` when Slint is updated.

Licence: of Slint's three, this project uses the GNU GPL version 3 (`i-slint-core/LICENSES/GPL-3.0-only.txt`; the
notices are left as they are); the patch is under the same terms.
