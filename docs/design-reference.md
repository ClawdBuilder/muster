# Design reference: Jig workbench

The owner wants muster's look to follow the Jig workbench web app (his own project, served locally at
`http://localhost:42955/`). Captured on 2026-12-03 from the page's stylesheet and from the one page that
opens without a session address.

## What was seen

Only the "This page cannot open" page. The workbench needs a one-time address printed by `jig ui`, so
its real screens (lists, panels, controls) were **not** seen. Look at them before designing muster's screens.

That page shows: a near-black warm background; a small label tab in the accent colour with a diagonal
right edge, sitting on a one-pixel accent line; a large heavy heading; body text in off-white; a quieter
second line in grey with a command in a monospace face.

## Colours (dark theme, from the stylesheet)

| Role | Value |
| --- | --- |
| Background | `#131311` |
| Surface / raised | `#161614` / `#1b1b18` |
| Line / strong line / control line | `#2c2d28` / `#4a4a43` / `#6a6962` |
| Text / second text / muted | `#f0efe9` / `#d9d8d0` / `#9e9d95` |
| Accent (text on accent) | `#e6f438` (`#131311`) |
| Selected row | `#23241b` |
| Ask (text / background / line) | `#f2dc6d` / `#322c14` / `#6b5e26` |
| Deny (text / background / line) | `#f49c92` / `#351c19` / `#6e3530` |
| Allow (text / background) | `#8fe3a8` / `#1b2f21` |

The stylesheet also has a light theme (background `#efefe9`, text `#131311`, accent text `#4f5500`).

Fonts: Bricolage Grotesque for text, JetBrains Mono for code. A terminal draws its own font, so only the
colours, the spacing habits and the shapes (label tab, thin accent line) can carry over.

## What a terminal can and cannot take from it

- Can: the palette (terminals with 24-bit colour), one accent colour used sparingly, thin single-line
  borders, a selected-row tint, the three status colours for "needs you / refused / fine".
- Cannot: the fonts, the diagonal tab edge (it can be suggested with block characters), animation easing.
- Must check: terminals limited to 16 or 256 colours, and light terminal backgrounds. The palette needs a
  fallback for both.
