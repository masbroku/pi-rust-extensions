# Zentui

A native Rust port of parts of [`pi-zentui` 0.36.0](https://www.npmjs.com/package/pi-zentui/v/0.36.0) for pi-rust. It runs in `pi-rust-ext-extra` and does not load Node, TypeScript or the npm package.

Install with `pi install marketplace:zentui`. Open `/zentui` and use **Tab** or **Shift+Tab** to change sections, **↑/↓** to select a row, **Enter** to change it, and **Esc** to go back or close. Changes save immediately. A preset changes the editor, user messages and footer together without replacing the other preferences.

```text
/zentui preset opencode
/zentui preset opencode-copy-friendly
/zentui preset rail
/zentui preset minimalist
/zentui editor toggle
/zentui messages disable
/zentui statusline enable
/zentui viewport-indicators toggle
/zentui format "$cwd( on $git_branch)$fill$model$join_sep$context$join_sep$cost"
/zentui format clear
```

Direct sections: `appearance`, `editor`, `user-messages`, `thinking`, `working-line`, `tool-display`, `footer`, `segments`, `git`, and `extensions`. `/zentui migrate` asks before saving the resolved component selections. `status`, `statusline` and `status line` are aliases for `footer`. Disabling the footer restores Pi's native footer. Hidden shows only allowed extension statuses. Avoid running two extensions that replace the same footer, prompt or tool rows.

## Settings

Zentui reads `<agentDir>/zentui.json` (normally `~/.pi/agent/zentui.json`). No file is needed. Malformed JSON produces a warning; a save will not overwrite it. Partial settings are enough:

```json
{
  "icons": { "mode": "ascii" },
  "components": {
    "editor": { "style": "opencode" },
    "workingLine": { "spinner": "braille", "turnSummary": false },
    "toolDisplay": { "enabled": true, "style": "balanced" },
    "footer": {
      "style": "starship",
      "styles": {
        "starship": {
          "contextStyle": "text+gauge",
          "pathDisplay": { "mode": "repository" },
          "segments": { "modelInfo": true }
        }
      }
    }
  }
}
```

The default selection is Opencode, framed messages, a Starship footer, and the working line with a settled summary. These are the package's runtime defaults, even though its README table says the working line is off. Tool display and thinking customization start disabled. Use `/reload` after editing JSON or changing which tools have renderer slots. Pi requests renderer registration before the first session event, so the launch environment's `PI_CODING_AGENT_DIR` must identify the same profile as the host. `--describe` exposes command usage, not the configuration file: the SDK only permits settings files below `ext/`.

Starship accepts `$name`, `${name}`, optional groups `( on $branch)`, `$join_sep` between nonempty fields, and one or two `$fill` boundaries. If the wide row cannot fit, it tries two rows before packing `compactFormat` with `$wrap` and `$wrap_sep`. `format clear` restores the built-in wide segments without changing `compactFormat`. Examples of fields: `cwd`, `session_name`, `git_branch`, `git_status`, `runtime`, `package_version`, `model`, `provider`, `thinkingLevel`, `tokens`, `context`, `cost`, `cache_read`, `cache_write`, `subscription`, and `auto_compaction`.

Git status, local package versions and runtime probes run only for trusted projects. The host supplies the branch and session statistics. `projectRefreshIntervalMs: 0` turns off periodic project probes. Account quota is off by default. Setting `codexQuota: true` on an active editor or Starship footer permits `usage.get` for the current OpenAI/Codex login. The extension does not read credentials or make provider requests itself.

## Host support and differences

- `ui.chatStyle` supplies message prefixes and prompt layouts. Hosts with `userMessageStyle` support can draw framed, copy-friendly, compact and labeled messages. `ui.promptRail` enables the rail, spaced rail and spaced prompts with inline metadata. Older hosts get the nearest prompt layout and a metadata widget. Minimalist uses a frame and metadata rows rather than embedded custom borders. Exact completion menus, selector borders, editor transfer, mouse handling, viewport controls and OSC copy handling are not ported. Some preferences, including viewport indicators, are persisted for compatibility only.
- `ui.working` supplies spinner frames and a working message. The host controls placement. Text animation, timing, token-rate estimates, overlapping runs and thinking display differ. Thinking uses Pi's folded label or its normal stream, not the npm package's private Rail/Tree/Streaming renderers. Summaries use `agent_settled` and the `zentui-turn-summary` entry type.
- `footer.extensionStatuses` is needed to show other extensions' statuses. Native mode does not intercept `setStatus`. The JSON-RPC event bus receives `zentui:variable` and `zentui:working-line-segment` updates but cannot mutate synchronous JavaScript capability probes. Publisher control sequences other than SGR are removed, including hyperlinks. Very narrow layouts, grapheme widths, atomic value clipping and theme colors may differ.
- Project discovery covers common package manifests and eight runtime families, not every Starship probe. GitHub PR/CI checks, provider-header quota tracking, OMP-specific metadata and Oh My Pi are not included. Unknown template fields normally render empty.
- `toolRenderers` styles Pi's seven built-ins and explicit custom slots. Pi retains tool execution and existing renderer precedence. This port does not override another renderer, discover MCP namespaces, render pending preimages, reproduce Bash syntax highlighting, or implement the full upstream adaptive diff and expanded-output behavior. Errors remain visible. Tool display ownership changes require `/reload`.
- The keyboard panel exposes a subset of the upstream controls. It has no animated previews, color editor or free-form template editor. Legacy flat keys are supported for common settings, not every historical migration.

## Verification

Run `cargo test --locked -p pi-ext-zentui` and `cargo clippy --locked -p pi-ext-zentui --all-targets -- -D warnings`. The tests drive the extension's real JSON-RPC server through `pi_ext_sdk::test_util::TestHost`.

`tests/oracle.json` contains outputs captured from the extracted `pi-zentui-0.36.0.tgz` (SHA-256 `a59cb5c8f71abd14af2581583e9fe4b749ac9d24d21fa436f82a01e43d23d94e`). The capture used Node 24.19 with TypeScript transformation, locally installed Pi TUI and coding-agent 0.84.4, and a stub context and theme. Those local peers predate the package's declared minimum. They supplied text measurement, truncation, and host primitives, not a full interactive Pi runtime.

- `installFooter` with the snapshot in `tests/protocol.rs`: five configurations at 11, 25, 35, 70 and 125 columns. Tests compare text including padding, plus the complete ANSI default row at 125 columns.
- `saveComponentPreset`: four JSON documents starting with obsolete flags and a future message style. `composeWorkingLineRow` and `renderTurnSummaryFormat`: one deterministic example each.
- `createToolDisplayRenderers`: seven built-ins across Opencode, Balanced and Verbose, comparing each call, collapsed result and expanded result at 90 columns after stripping ANSI and trailing padding. The samples use `one\ntwo\n` as the result text and `-1 one\n+1 two` for the edit diff.

`src/defaults.json` is data from the package's `mergeConfig({})`, icon sets, component presets and tool preset patches. See [LICENSE](LICENSE) and [NOTICE](NOTICE) for attribution.
