# Design reference: Jig workbench

muster's look follows the Jig workbench, a web app of the owner's that runs on their own machine. This
file records what muster takes from it. The workbench's design notes and its ticket, inbox, board and
activity screens were read before muster's screen was reworked on 2026-12-05.

## The rules muster follows

| Rule of the workbench | In muster |
| --- | --- |
| **Normal states are quiet.** What is allowed, done or current is plain text. Only what asks for a decision or was refused has colour. | "current" is plain, and a row with no version shows no status word in the list ("no version" stays in the counts and CLI output). "update" (for "update available"), "not checked" and "cannot tell" are amber. "broken" is coral. No status is green. |
| **Lime has a budget.** It marks the open item, its tab and line, and the live dot. It is never the colour of a button, a heading or a decision. | Lime is the mark of the selected row, the tab and rule of its record, the nodes of its evidence and the "Ready" square. Keys and the program's name are plain. |
| **On a light background lime is a fill only.** Lines and text that would be lime are olive. | The tab keeps its lime fill under dark text. The mark, the rule and the nodes are olive. |
| **A label names a group.** Small capitals in the muted colour, with a count. | `AGENTS  6`, `PROGRAMS  3`, `ACTIONS`, `EVIDENCE`, the column names, `GROUPS` in the sidebar. `ACTIONS` and `EVIDENCE` end in a quiet rule. |
| **A rule, not a shadow.** Depth is a one-pixel line or a step in tone. Corners are square. | Single-line rules. The sidebar, the record beside the list and a notice are one tone above the background. |
| **A solid edge means present. A dashed edge means waiting.** | The confirmation, an empty list and a reading still to come are dashed. A notice and the panel of a running action are solid. The chooser of a manager for an adoption is solid too: it is a choice, and the confirmation after it is the gate. The run that moves along that panel's track is amber, like the "Reading" square. |
| **No filled main button.** The action is set apart by weight. | In the confirmation the keys `y` and `n` are bold. Nothing is filled with lime. |

The workbench draws a ticket as a line of stages with a node for each, and a hold as a bar across that
line. muster draws a row's evidence the same way: an open node for each fact that led to the versions, a
filled node for the installed and the latest version, and a bar where a reading stopped.

The whole evidence is in the record opened with `enter`. A fact that fits is one line, and where it was
read from follows it in brackets. A fact that does not fit has where it was read from on lines of its own
under it. Beside or under the list most facts would repeat the fields above them, so there the record
shows only the bars, the stub of a reading still to come, and the Go build information of an unknown
file. When the record fits, its tab says `enter for evidence`.

The record's fields share one column, with at least two spaces after the longest name. Under `ACTIONS`
each action starts with its key and its verb, and its command starts in the same column as the values
above. The command names the program, not its path: the confirmation shows the full path before anything
runs. A held update or adoption, and a hint, have a `·` where the key would be.

## The parts of the screen

The workbench has a sidebar (groups with a count in a small box, the open entry tinted), a main view
with its heading on a rule, and a status bar (a square dot with a word, counts, the version at the right).
muster has the same three parts. The sidebar needs a window of 132 columns. Below that the groups are
only the labels in the list.

## Colours

| Role | Dark | Light |
| --- | --- | --- |
| Background | `#131311` | `#efefe9` |
| Surface (sidebar, panels) | `#161614` | `#e8e8e1` |
| Raised (count boxes) | `#1b1b18` | `#f7f7f2` |
| Selected row | `#23241b` | `#e3e7c2` |
| Line / strong line | `#2c2d28` / `#4a4a43` | `#d3d2c8` / `#a3a297` |
| Text / second text / muted | `#f0efe9` / `#d9d8d0` / `#9e9d95` | `#131311` / `#2a2a26` / `#56554f` |
| Accent fill (text on it) | `#e6f438` (`#131311`) | `#e6f438` (`#131311`) |
| Accent line and mark | `#e6f438` | `#6b7300` |
| Ask: text / fill / edge | `#f2dc6d` / `#322c14` / `#6b5e26` | `#6b5500` / `#f6edbf` / `#c9b048` |
| Deny: text / fill | `#f49c92` / `#351c19` | `#9a2a1f` / `#f8dcd6` |

The workbench also has an "allow" green (`#8fe3a8` on `#1b2f21`). muster does not use it, because the
workbench itself keeps allowed states plain.

## What a terminal cannot take

- The fonts (Bricolage Grotesque and JetBrains Mono). A terminal draws its own.
- The slanted edge of the tab. In a terminal the tab is square. A `◣` after it was tried, but terminal fonts
  draw it at half the height of the tab, so the edge looked jagged.
- Motion.

## Fallbacks

- **256 colours:** each colour is mapped to the nearest of the 256.
- **16 colours:** the terminal's own named colours. Yellow for ask, light red for deny, light green for
  the accent, dark grey for muted text. There are no fills, so a status is coloured text and the
  selected row is reverse video.
- **`NO_COLOR`, or output that is not a terminal:** no colour. The selected row is `>` and reverse video,
  and the tab is bold reverse video.
