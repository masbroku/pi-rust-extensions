# statusline

Created 2026-10-30. Last updated 2026-12-26.

A footer status line for pi-rust. It replaces the built-in `statusLine` setting and renders with `ui.setFooter` from the ctx snapshot, the footer data (`sessionStats`, `runState`, `gitBranch`), and events. It renders again when the footer width changes.

- `builtin` (default): presets, palettes, chip shapes, icons, and segments drawn natively.
- `command`: runs a shell command with Claude Code style JSON on stdin (`COLUMNS` set) and shows up to 8 lines from the first 4 KiB of output. Runs are debounced; `refreshInterval` (seconds, at least 1) also reruns it.
- `claude`, `cursor`: the `statusLine` command of `~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR`) or `~/.cursor/cli-config.json`.
- `codex`: the `[tui] status_line` items of `~/.codex/config.toml` (or `$CODEX_HOME`).
- `off`: pi's default footer.

## Commands

- `/statusline`: choose global or project scope, then edit the source, appearance, or layout. Project scope requires a trusted project. Appearance choices save at once; **Modules / order** and **Badge colors** save when you apply them. While the editor is open, pi's footer shows the edited status line and the value under the cursor of an open list. Esc on a list shows the saved value again, and closing the editor shows the saved status line.
- `/statusline <preset | command | from-claude | from-cursor | from-codex | off>`: switches directly.

Use Home and End to jump to the first and last items, or Page Up and Page Down to move ten items. Type to filter a list of choices. In **Modules / order**, use ← and → to move a module, Delete to remove it, or Enter to move it between rows. Ctrl+S applies the layout or badge list. Esc discards the draft. Ctrl+U clears a search. If saving fails, the draft stays open for another attempt.

## Presets and modules

Run `/statusline focus` for a single plain row, `/statusline monitor` for the current tool and context meter, or `/statusline ledger` for routing, cache and cost totals. Use **Palette** to change the colors without changing the layout.

**Pill shape** includes `rail` (a colored vertical mark) and `underline` (colored underlined text). Neither requires a Nerd Font. **Context meter** changes the ten cells of `contextBar` without changing their meaning. Choose `line`, `braille`, `blocks`, `dots` or `ascii`. If the current layout has no bar, select `contextBar` in **Context display** first. **Right padding** reserves columns at the right edge of builtin rows, including the activity row. Both margins accept 0–40 columns in JSON.

```json
{
  "type": "builtin",
  "preset": "monitor",
  "theme": "tidepool",
  "contextBarStyle": "blocks",
  "padding": 1,
  "rightPadding": 1
}
```

Choose **Modules / order** to place these individually:

| Module | Shows |
| --- | --- |
| `modelName` | Model display name, or its ID when no name is available |
| `routedModel` | Destination model and its thinking level when routed |
| `activeTools` | The earliest running tool name and the count of additional calls, such as `read +2`. No arguments or results. |
| `contextRatio` | Context tokens and window size, such as `32k / 128k` |
| `cacheRead` | Tokens read from cache, hidden at zero |
| `cacheWrite` | Tokens written to cache, hidden at zero |

## Extension activity

The builtin footer adds a row when an extension reports activity. The row disappears when every summary clears. On narrow terminals it drops chip decoration and shortens state labels: ● running, ◌ queued, ✓ completed, ✗ failed, ■ killed, ◷ timed out.

In **Modules / order**, choose **Add to row** and search for `activity` to place any of these modules:

| Module | Shows |
| --- | --- |
| `subagents` | Running and queued agent counts |
| `backgroundTasks` | Background task counts by state, including failures |
| `daemon` | Daemon session status or agent counts when the daemon's status line is enabled |
| `extensions` | Other publishers in ID order |

**Extension activity** (`activityDisplay`) defaults to `auto`: the extra row only includes modules you haven't already placed. Choose `manual` to show just the modules in the layout, or `hidden` to hide all activity. For example:

```json
{
  "activityDisplay": "manual",
  "segments": [["dir", "fill", "modelWithReasoning"], ["subagents", "backgroundTasks", "daemon"]]
}
```

Command scripts receive an `activity` object keyed by publisher ID (`subagents`, `background-tasks`, `daemon`, etc.). Imported Codex layouts do not add a row. Update the publishing extensions along with statusline: older versions only write to pi's own UI.

### Publish a summary

Native extensions can call `host.publish_activity("build", Some("build: running")).await` and clear with `host.publish_activity("build", None).await`. This opt-in API is separate from `ui.setStatus`. Only send short public text: the extension bus and command scripts can read it. Do not send paths, prompts, command output, or credentials.

Other publishers can emit `{"sessionId":"demo","id":"build","text":"build: running"}` on `statusline:activity`. Use the current session ID (null if absent), a unique ID of 1–64 ASCII letters, digits, dots, hyphens or underscores, and plain text. Send null for `text` to clear. Reply to `statusline:activity:sync` for your session with the current summary. The SDK handles replay and deduplication. The footer accepts up to 32 publishers and 160 characters per summary.

## Model and speed

The `thinking` and `modelWithReasoning` modules update on Shift+Tab and `/thinking`. A routed model can show both levels, for example `router high → physical low`. The `cost` module marks subscription providers with `(sub)`.

Use `/fast` to change speed. In builtin and imported Codex layouts, **Fast indicator** controls only the display:

| Choice | `fastModeDisplay` | Result |
| --- | --- | --- |
| When on | `active` (default) | Show **⚡ FAST** while Fast Mode is active, or **FAST** without icons. |
| When supported | `available` | Also show **Fast off** on supported models using normal speed. |
| Hidden | `hidden` | Omit the indicator. |

The indicator follows the first `model`, `modelName` or `modelWithReasoning` module and its adjacent thinking level. Add a `fastMode` module to place it elsewhere or give it a custom color. For example:

```json
{
  "fastModeDisplay": "available",
  "segments": ["modelWithReasoning", "fastMode", "fill", "contextBar"]
}
```

Pi v0.13.8 and earlier do not report Fast Mode to extensions. On these hosts the indicator stays hidden. Use `/fast status` to check speed. Command scripts receive `fast_mode` as `{ "active": true, "available": true }` with the current booleans, or `null` when Pi omits the data.

## Config

`~/.pi/agent/ext/statusline.json` (global) and `<cwd>/.pi/ext/statusline.json` (project, wins per key). The keys are: `type`, `preset`, `chip` (`style`), `theme`, `colorStyle`, `icons`, `layout`, `contextBarStyle`, `rightPadding`, `fastModeDisplay`, `activityDisplay`, `segments`, `separator`, `colors`, `padding`, `command`, `refreshInterval`. In a git worktree without this file, the main checkout's copy applies.

The project editor previews inherited values. Choosing a project preset resets inherited layout and style overrides for that project. Choosing **preset** for just the shape, palette, icons or separator resets only that setting. The editor writes `null` to mask a global override; deleting the key inherits the global value again.

Without either file, the old `statusLine` setting applies (through `settings.get`, with `command` from `~/.pi/agent/settings.json` only). Without that too, the `minimal` preset applies.

In a project that is not trusted, `command` and the `command`, `claude`, and `cursor` types come from the global layer only; the extension says so once.

## Builtin spacing

Block, rounded, Powerline and slanted badges touch by default. Rounded caps wrap the whole group. Powerline and slanted shapes use a thin divider when adjacent fills match. **Separator** adds a gap or symbol between badges. Choose **none** (`"separator": ""`) to join them again.

**Alignment** controls each row. `spread` pushes modules after `fill` to the right, even if the left side is empty. `stacked` breaks at `fill`. The other modes ignore `fill`: `compact` groups badges on the left, `center` centers the group, and `right` aligns it to the right. Margins apply before alignment.

In **Modules / order**, press Enter on a module, then choose **width ≥ 80** to hide it below 80 columns. Choose **always show** to remove that limit. Ctrl+S saves the layout. In JSON, `minWidth` accepts any nonnegative number of whole terminal columns, including margins:

```json
{
  "preset": "powerline",
  "segments": [
    "dir", {"segment": "branch", "minWidth": 60},
    "fill", "modelWithReasoning", {"segment": "contextBar", "minWidth": 80}
  ]
}
```

The width check happens before fitting. If space is still tight, the renderer can shorten paths, session names and model labels, reduce a context bar to its percentage, or omit secondary badges. A hidden activity module does not reappear on the automatic row.

**Color style** (`colorStyle`) defaults to `tonal`. The model uses the palette accent. The other badges use related shades until context or usage reaches a warning threshold. Choose `vivid` for the original per-module colors. For the copper Powerline look, set `{"preset":"powerline","theme":"pi-rust","colorStyle":"vivid","icons":"unicode","contextBarStyle":"braille"}`.

Named palettes adjust low-contrast text for Pi's light or dark appearance. Terminal tokens and explicit badge colors take precedence.

## Badge colors

Open `/statusline`, choose a scope, then choose **Badge colors**. Select a badge by its row and position to change its background or text color. Two copies of the same module can have different colors. Literal text badges can also have their own colors.

Choose a color token, a swatch, or a custom `#rrggbb` color. The footer previews the highlighted color. Apply saves the badge colors; Esc discards unsaved changes. Reset removes that badge's background and text overrides and restores its inherited colors. Backgrounds appear on block, rounded, powerline, and slanted shapes. Plain, brackets, dot, rail, and underline shapes use text colors.

**Palette** shows labeled badges for the highlighted scheme and swatches for the others. On a narrow terminal the preview shrinks to three badges or six swatches. Type a name, color or style such as `blue`, `muted` or `dark` to filter the list. The footer previews your current layout; Enter saves and Esc cancels.

| Look | Palettes to try |
| --- | --- |
| Dark with one bright accent | `carbon`, `midnight`, `signal` |
| Muted and warm | `everforest`, `kanagawa`, `espresso`, `velvet` |
| Light backgrounds | `catppuccin-latte`, `rose-pine-dawn`, `frost`, `paper` |
| Vivid colors | `synthwave`, `cobalt`, `citrus`, `aurora` |
| Soft colors | `orchid`, `tidepool`, `pastel`, `nord` |

Filled badges pick dark or light text against the displayed background unless you set a text color yourself. In 256-color mode the renderer chooses between the terminal's color cube and its grayscale ramp before checking contrast.

For example, this draws two model badges with different colors:

```json
{
  "type": "builtin",
  "chip": "block",
  "theme": "ocean",
  "segments": [
    {"segment": "model", "background": "#245a81", "foreground": "#ffffff"},
    {"segment": "model", "background": "#f6c177", "foreground": "#202020"}
  ]
}
```

`foreground` and `background` accept `#rrggbb` or a pi color token: `accent`, `text`, `muted`, `dim`, `success`, `warning`, `error`, or `border`. Tokens and the `terminal` palette use the colors of pi's current theme and its color mode, and follow theme changes (pi-rust 0.12.3 and later, through `ui.getTheme`). Older pi versions map tokens to the basic terminal colors. An invalid value falls back to the inherited color. Existing per-badge `color` and the `colors` map still work: they set text color on text-only shapes and background color on filled shapes. Explicit `foreground` and `background` take precedence for their own channel. Changing a palette keeps badge overrides. Selecting a preset resets the layout and its per-badge overrides; the `colors` map stays.

## Usage segments

`usage` and `usageReset` show the subscription limits of the current model's provider (`anthropic`, `openai-codex`, `cursor`, `xai`, `google-antigravity`) from pi's `usage.get`, as `/usage` shows them. Add them in `/statusline` under "Modules / order", or in `segments`.

When pi reports the login of its latest request for the model (footer data `sessionStats.authProvider`), the segments show that login. So under the `subscription-router` extension they show the account that served the request, such as `anthropic-2`, and under a `router/<profile>` model the account of the routed model.

| Segment | Example |
| --- | --- |
| `usage` | `5h 42% · wk 18%` |
| `usageReset` | `5h 42% (2h13m) · wk 18% (3d)`, with the time to each reset |

- Labels: a 5-hour window is `5h` and a week is `wk`. `Weekly Opus` is `wk Opus`, `Gemini Models: Weekly` is `Gemini wk`; Cursor's `Total`, `Auto`, and `API` stay as they are.
- Color: the context roles, by the highest window: above 90% high, above 70% warn, else ok.
- Hidden for other providers, for a provider without a login or with a fetch error, and under pi versions without `usage.get` (pi-rust 0.8.2 and older).
- The extension checks for visible usage modules every two seconds and redraws when the reply arrives. It asks pi for the usage once a minute at most after runs and after a window resets, and every 15 minutes otherwise. It does not ask before a `retry-after` time (at most an hour), and a run does not make it ask for a login without usage data. It never bypasses pi's cache, which keeps each result for 60 seconds (5 minutes for `google-antigravity`), so other extensions' reads count too.

`contextBar` fills ten cells from left to right in steps of 5%. Presets that include the meter use `line` by default, with a lighter stroke for the unused track (`━━━━╾───── 45%`). Adding the meter to a preset without one keeps the `braille` default (`⣿⣿⣿⣿⣿⣿⡇⠀⠀⠀ 65%`). Set `contextBarStyle` to override either default. Use `"contextBarStyle": "ascii"` on terminals that display line-drawing characters at double width.

- Parts: under pi-rust hosts with `ctx.getContextBreakdown`, the cells are split by part of the context: system prompt, built-in tools, extension tools, MCP tools, context files, skills, user messages, assistant messages, and tool results. Each part has a mild shade of the segment color, and a cell has the shade of the part that fills its left half.
- The extension asks pi for the breakdown only while a line shows `contextBar`: at the session start and after each turn, a compaction, a tree move, or a model change.
- Other hosts draw the bar in one color.
