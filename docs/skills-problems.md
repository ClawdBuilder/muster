# Skills: problems the owner wants muster to solve

The owner raised these on 2026-12-03 in another session (the Wheelhouse Herdr layout), while looking for a
way to see the skills their Claude Code can use. Machine facts and a screenshot are in
`docs/private/skills-on-this-machine.md` and `docs/private/skills-command.png`.

## The problems

1. **A skill's name doesn't say what it does.** Claude Code's `/skills` lists each skill with its source
   (`user`, `plugin`, `claude.ai sync`), flags such as `locked by author` and `user-only`, and a token
   estimate. It doesn't show the description, so the owner can't tell what a skill is for without opening
   its `SKILL.md`. With 38 skills in WSL alone the list also scrolls ("↓ 9 more").
2. **It must not depend on Herdr.** A Herdr pane was tried and rejected: "this herdr pane limit us to
   herdr". The tool has to work in any terminal.
3. **A list is not enough; the owner wants control.** Rejected for the same reason: "this are just list I
   cant control". Each skill needs actions, not only a row.
4. **Look: inspired by Jig workbench.** The owner wants the terminal tool's design style to follow the Jig
   workbench web app (served locally at http://localhost:42955/, page title "Jig workbench"; the owner's
   own project). Nothing of that design was captured yet: look at it before designing the screens.

## Existing tools looked at (all rejected)

All are Herdr desktop mods, so all fail problem 2. None gives control (problem 3) beyond copying a name or
sending it to an agent.

| Tool | What it does | Notes |
|---|---|---|
| sahksas/herdr-fathom, `fathom-skills` (Apache-2.0) | Skills of the focused terminal's Claude: repository `.claude/skills`, then the user's | Works on Windows (Node fs, PowerShell for folder times) and on WSL (`sh` on that machine). Reads `CLAUDE_CONFIG_DIR` from `/proc/<pid>/environ` of the running claude. Misses plugin and claude.ai-synced skills. Click copies `/name` |
| AlexJoom/herdr-skills-manager (MIT) | Pin skills per project, see if one already ran there, send it to the agent; browse by plugin | Needs `sh`. Reads `installed_plugins.json` |
| reeeeeee-dev/herdr-skills-modal | A dialog of every skill the agents can load | Needs `sh`. Also reads OpenCode and `~/.agents/skills` |
| debug-null/herdr-mods `skills`, iammiracle/sweetherdr `sweetskills` | Skill lists | Need `python3` |
| tinh2/herdr-skills-hub (MIT) | Browse, install and sync from skills-hub.ai | Sends requests to an outside service; uses `npx` |
| raphaelmans/herdr-app `skillshare` | Front end for the skillshare CLI | Needs `sh` and skillshare |

## Where Claude Code's skills come from

What `/skills` shows comes from these places (checked on the owner's machines; `<cfg>` is
`CLAUDE_CONFIG_DIR`, else `~/.claude`):

- **User:** `<cfg>/skills/<name>/SKILL.md`.
- **Plugins:** `<cfg>/plugins/installed_plugins.json` lists each plugin's `installPath` (for example
  `<cfg>/plugins/cache/<marketplace>/<plugin>/<version>`); its skills are `<installPath>/skills/*/SKILL.md`,
  shown as `<plugin>:<skill>`. A plugin can also be linked into `<cfg>/skills/<plugin>/skills/*`.
- **claude.ai sync:** `<cfg>/skills/synced/<bucket-id>/<skill>/SKILL.md`, with an empty
  `.bucket-<bucket-id>` marker file beside the folder. These are managed by Claude, not the owner.
- **Repository:** `.claude/skills/*/SKILL.md` at the repository root.
- Each `SKILL.md` starts with YAML front matter holding `name` and `description`; descriptions can be
  folded (`>`) or block (`|`) scalars over several lines.
