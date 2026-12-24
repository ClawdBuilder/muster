# Design reference: Jig workbench

muster's look follows the Jig workbench, a web app of the owner's that runs on their own machine. This
file records what muster takes from it. The workbench's design notes and its ticket, inbox, board and
activity screens were read before muster's screen was reworked on 2026-12-05.

## The rules muster follows

The default colours follow Jig. The group list, inventory and preview take inspiration from Yazi. Opening a review dims the inventory so the decision and its keys stand out. The colour picker keeps the inventory bright so you can see the preview.

| Rule of the workbench | In muster |
| --- | --- |
| **Normal states are quiet.** What is allowed, done or current is plain text. Only what asks for a decision or was refused has colour. | "current" is plain, and a row with no version shows no status word in the list ("no version" stays in the counts and CLI output). "update" (for "update available"), "not checked" and "cannot tell" are amber. "broken" is coral. No status is green. |
| **Mint has a budget.** It marks the open item, its tab and line, and the live dot. It is never the colour of a button, a heading or a decision. | Mint is the mark of the selected row, the tab and rule of its record, the nodes of its evidence and the "Ready" square. Keys and the program's name are plain. |
| **On a light background mint is a fill only.** Lines and text that would be mint are teal. | The tab keeps its mint fill under dark text. The mark, the rule and the nodes are teal. |
| **A label names a group.** Small capitals in the muted colour, with a count. | `AGENTS  6`, `PROGRAMS  3`, `ACTIONS`, `EVIDENCE`, the column names, `GROUPS` in the sidebar. `ACTIONS` and `EVIDENCE` end in a quiet rule. |
| **Thin borders.** A line or a step in tone gives the panel depth. Corners are square. | Single-line rules. The sidebar, the record beside the list and a notice are one tone above the background. |
| **Make reviews distinct.** | Program confirmations and restore prompts have a dashed edge. Skill reviews name the folders and possible readers on a neutral panel. Warning marks and text identify consequences even without colour. |
| **No filled main button.** The action is set apart by weight. | In the confirmation the keys `y` and `n` are bold. Nothing is filled with mint. |

The workbench draws a ticket as a line of stages with a node for each, and a hold as a bar across that
line. muster draws a row's evidence the same way: an open node for each fact that led to the versions, a
filled node for the installed and the latest version, and a bar where a reading stopped.

The selection preview shows the version or problem, who manages the program and a relevant next action.
Paths, commands and evidence belong in the full record, opened with `enter`. Each fact has its source
in brackets or on the next line. Even at 60 columns, the list keeps the status and, for a combined
inventory, the system. The manager column gives way first.

Confirmations show the changes and warnings from the plan. Long panels show the scroll position.
The user can scroll with the arrow keys, Page Up and Page Down, or jump to either end with Home and End.
Confirmation becomes available when the last line is visible. Below 60 × 12 only quit is available.

The record's fields share one column, with at least two spaces after the longest name. Under `ACTIONS`
each action starts with its key and its verb, and its command starts in the same column as the values
above. The review keeps the manager command and any destructive targets visible. Press `d` to check
the executable and target paths. A held update or adoption, and a hint, have a `·` where the key would be.

## The parts of the screen

At 132 columns, a sidebar lists each group on one line, with a count and an optional attention mark.
At 150 columns the preview moves beside the list. Smaller windows show it below the list when there
is space. Skill rows can represent several installations with matching labels. Counts follow the
grouped rows. Comparing files is a separate action.

## Colours

These are the default palettes. Press `t` to choose a background, including black with lime accents,
or set individual colours. The [guide](guide.md#layout-and-colours) covers the picker and `theme.toml`.

| Role | Dark | Light |
| --- | --- | --- |
| Background | `#10171c` | `#f4f8f8` |
| Surface (sidebar, panels) | `#152027` | `#eaf1f2` |
| Raised (count boxes) | `#1d2c34` | `#ffffff` |
| Selected row | `#193c3e` | `#ccebe5` |
| Line / strong line | `#293841` / `#51656e` | `#cfdddf` / `#9fb2b7` |
| Text / second text / muted | `#eef5f6` / `#cfdee2` / `#a0b4bd` | `#10171c` / `#263c43` / `#486069` |
| Accent fill (text on it) | `#79dfca` (`#10171c`) | `#79dfca` (`#10171c`) |
| Accent line and mark | `#79dfca` | `#116c60` |
| Ask: text / fill / edge | `#ffcf81` / `#382c1c` / `#856032` | `#804b08` / `#fff2d8` / `#ba8944` |
| Deny: text / fill | `#ff9f99` / `#41252b` | `#982e37` / `#ffe4e6` |

A green check marks a verified action result. Current inventory rows use plain text.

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
