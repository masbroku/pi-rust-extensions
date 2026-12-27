# RTK

RTK asks the installed [RTK CLI](https://github.com/rtk-ai/rtk) to rewrite Pi's `bash` calls. It can also shorten completed `bash` and `grep` results. File reads stay exact by default.

## Setup

1. Install `rtk` on Pi's `PATH`. Run `rtk --version` in the shell that starts Pi.
2. If you use `npm:pi-rtk-optimizer`, disable it before enabling this extension. Both register `/rtk` and handle the same tool calls.
3. Run `pi install marketplace:rtk` and start a new session.
4. Run `/rtk verify` and `/rtk preview git status`. Preview asks RTK for a decision without executing `git status`.

You don't need to install a separate RTK hook. To review suggestions before switching to automatic rewrites, open `/rtk`, select **Mode**, and choose **suggest**. Suggestions don't change commands. Result compaction has its own switch.

## Commands

| Command | Action |
| --- | --- |
| `/rtk` | Change a setting. Without a UI, show settings. |
| `/rtk show` | Show active settings and the last executable lookup. |
| `/rtk path` | Show the settings file in use and the native save path. |
| `/rtk verify` | Find RTK again and print its version and path. |
| `/rtk preview <command>` | Show the proposed rewrite, a denial, or no rewrite. |
| `/rtk stats` | Show session rewrites, suggestions, errors, and characters removed per tool. |
| `/rtk clear-stats` | Clear session counts. |
| `/rtk reload` | Read settings again and clear executable discovery and notice history. |
| `/rtk reset` | Replace native settings with defaults. |
| `/rtk help` | List commands. |

`/rtk stats` counts only the text this extension removed after tool execution. `rtk gain` reports the CLI's separate estimates. The extension leaves `RTK_DB_PATH` and RTK's default database alone.

## Settings

Global settings live at `$PI_CODING_AGENT_DIR/ext/rtk.json` (normally `~/.pi/agent/ext/rtk.json`). The first save uses the native path. If the file doesn't exist, the extension reads `extensions/pi-rtk-optimizer/config.json` under the same agent directory. It never writes the npm file. A project cannot change the rewrite policy through a local copy of these settings.

For example, this suggests rewrites, limits output to 8,000 characters per text block, and leaves reads untouched:

```json
{
  "mode": "suggest",
  "outputCompaction": {
    "truncate": { "maxChars": 8000 }
  }
}
```

`enabled`, `guardWhenRtkMissing`, and `showRewriteNotifications` default to `true`. `mode` defaults to `rewrite`. Invalid settings disable RTK on startup. A failed `/rtk reload` leaves the active settings in place.

Under `outputCompaction`:

- `enabled`, `stripAnsi`, `aggregateTestOutput`, `filterBuildOutput`, `compactGitOutput`, `aggregateLinterOutput`, `groupSearchOutput`, and `trackSavings` default to `true`. Filters summarize passing test lines, build progress, git status hints, repeated lint lines, and adjacent search hits in the same file. They don't infer a command type for pipelines or chains.
- `truncate.enabled` defaults to `true`. `truncate.maxChars` defaults to 20,000 (1,000–200,000), matching the default `tool-results` storage threshold. Successful `bash` and `grep` results over the limit lose their middle, including large diffs. RTK marks the omission but does not store a copy.
- `readCompaction.enabled` defaults to `false`. If enabled, explicit ranges and reads of 80 lines or fewer still pass through. `preserveExactSkillReads` defaults to `true` for paths with a `skills` component. Read truncation keeps whole lines, including edit anchors. Use `offset` and `limit` for exact lines before editing.
- `smartTruncate.enabled` defaults to `false` and limits long reads to `smartTruncate.maxLines` (default 220, range 40–4,000).
- `sourceCodeFilteringEnabled` defaults to `false`. For compacted reads, `sourceCodeFiltering` can be `none` (default), `minimal` (drop plain `// ` comment lines and repeated blanks), or `aggressive` (also fold deeply indented lines). These are lossy text filters, not language parsers.

Errors, images, `rtk recall` results, and results already marked by `tool-results` pass through. When using both extensions, put `tool-results` first and keep its `threshold` at or below `truncate.maxChars` to store long results before RTK cuts them.

## Native behavior

This is a native adaptation of [MasuRii's pi-rtk-optimizer 0.9.0](https://www.npmjs.com/package/pi-rtk-optimizer/v/0.9.0) ([MIT](LICENSE)). It uses Pi's settings picker and completed-result events rather than a custom modal and streaming updates. It doesn't add shell wrappers or Windows pipeline workarounds.

The first eligible call resolves `rtk` from absolute PATH entries. Each eligible command goes to `rtk rewrite -- <command>` as one literal argument. Decisions are never cached. Exit codes 0 and 3 can replace only `input.command`; Pi still handles approvals. Exit 1 leaves the command alone. Exit 2 with a pipeline denial message blocks in rewrite mode; a silent denial defers to Pi. An explicit `rtk` invocation, multiline script, or command of 128 KiB or more bypasses rewriting.

Missing RTK, a three-second timeout, an invalid response, or an unexpected exit leaves the original command intact. The missing-binary guard retries discovery after 30 seconds or immediately on `/rtk verify`. Output compaction works independently of the executable.
