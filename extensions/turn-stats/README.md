# turn-stats

Created 2026-12-27. Last updated 2026-12-27.

Shows generation speed, token usage, and cost after each turn or run:

```text
TPS 42.5 tok/s · TTFT 1.2s · 29.7s · in 567 · out 1.2K · stall 4.3s×1 · $3.60/M
```

```sh
pi install marketplace:turn-stats
```

A **turn** includes one model response and its tool calls. A **run** includes all turns for one prompt. The final banner shows the run totals, for example `… · 4 turns · done 15:42`.

| Field | Shows |
| --- | --- |
| `tps` | Tokens per second. `—` means the stream was too short or too bursty to measure. |
| `ttft` | Time to first token |
| `time` | Total time including tool calls |
| `in`, `out` | Input and output tokens: `567`, `1.2K`, `1.5M`, `1.2B` |
| `cache` | Tokens read from and written to the cache |
| `stall` | Number and total duration of pauses (500 ms or longer by default) |
| `rate` | USD per million tokens, including cached tokens. `~` marks an estimate. |
| `cost` | Total cost in USD (off by default) |
| `model` | Model ID (off by default) |

The banner skips fields with no data, such as `cache` when the model didn't use the cache.

## Commands

| Command | Action |
| --- | --- |
| `/turn-stats` | Show all available stats for the last turn. |
| `/turn-stats settings` | Edit banner settings in the TUI, Paseo, or an ACP client. |
| `/turn-export [type] [--full]` | Export custom entries from the current branch as JSONL. |

`/turn-export tps` exports just the turn stats. Other filters include `message` and custom entry types from other extensions. Add `--full` to include all branches.

Exports include model changes and branch summaries. Each entry links to its nearest exported ancestor, so the JSONL file contains the full tree for the selected entries. Files go to `$XDG_CACHE_HOME/pi-turn-stats/` or `~/.cache/pi-turn-stats/` with mode `0600` on macOS and Linux.

## Settings

`/turn-stats settings` opens a panel in the TUI. Each change saves at once and shows in the banner preview.

![The settings tab with a banner preview](../../docs/assets/turn-stats/settings.png)

| Key | Action |
| --- | --- |
| `↑` `↓` | Select a row |
| `←` `→`, `space`, `enter` | Change the value, or show or hide the field |
| `J` `K` | Move the selected field down or up |
| `tab` | Switch between settings and fields |
| `esc` | Close |

![The fields tab](../../docs/assets/turn-stats/fields.png)

Rows marked `project` are set by the project file, so the panel cannot change them. Paseo and ACP clients show menus instead of the panel.

Project settings in `<cwd>/.pi/ext/turn-stats.json` override `<agentDir>/ext/turn-stats.json`. Changes apply on the next prompt.

| Key | Default | Use |
| --- | --- | --- |
| `show` | `"turns"` | `"turns"` for turn totals, `"idle"` for run totals, or `"off"` to record stats without a banner |
| `every` | `1` | Number of turns to combine per banner when `show` is `"turns"` |
| `style` | `"line"` | [Banner style](#banner-styles) |
| `icons` | `"none"` | [Icon set](#icon-sets) |
| `fields` | `["tps", "ttft", "time", "in", "out", "cache", "stall", "rate"]` | Fields in display order |
| `placement` | `"chat"` | `"chat"`, `"popup"` above the editor (TUI only), or `"status"` in the status line |
| `popupSeconds` | `8` | Popup duration in seconds |
| `done` | `true` | Append `done` and the local time to completed runs. Cancelled runs skip this label. |
| `timestamps` | `false` | Prefix each banner with the date and time |
| `clock` | `"24h"` | `"24h"` or `"12h"` |
| `restore` | `true` | Restore the last stats on resume or after `/tree` |
| `stallMs` | `500` | Stall threshold in milliseconds (minimum 100) |
| `measure` | `"models"` | Time model streams (`"models"`), include ACP agents (`"all"`), or disable stream timing (`"off"`). See [Performance](#performance). |
| `remote` | `{}` | RPC and ACP overrides for the settings from `show` through `restore`, except `popupSeconds` |

RPC and ACP clients share `remote` settings. They default to one banner per run (`show: "idle"`), no icons, and no restore. Other settings inherit the top-level values. The settings menu in remote clients edits `remote` except for `measure`, which applies to all clients.

Remote clients display popups as chat notifications. ACP clients ignore `"status"`.

```json
{
  "style": "color",
  "placement": "popup",
  "remote": { "show": "turns", "every": 5, "style": "compact" }
}
```

## Banner styles

| Style | Example |
| --- | --- |
| `line` | `TPS 42.5 tok/s · TTFT 1.2s · 29.7s · in 567 · out 1.2K · $3.60/M` |
| `color` | `line` with TUI theme colors. Falls back to `line` in remote clients. |
| `compact` | `42.5 t/s  ⇥1.2s  29.7s  ↑567  ↓1.2K  $3.60/M` |
| `words` | `42.5 tokens/s, first token after 1.2s, total 29.7s, 567 in, 1.2K out, $3.60 per million tokens` |
| `ascii` | `TPS 42.5 tok/s \| TTFT 1.2s \| 29.7s \| in 567 \| out 1.2K \| $3.60/M` |

## Icon sets

Icons replace labels in `line`, `color`, and `compact`. The `words` style keeps the labels alongside the icons. `ascii` ignores icons. With icons off, `compact` still uses its built-in symbols.

| Icons | Example with `line` |
| --- | --- |
| `unicode` | `↯ 42.5 tok/s · ⇥ 1.2s · ◷ 29.7s · ↑ 567 · ↓ 1.2K · ≡ r 12.3K · ‖ 4.3s×1 · $3.60/M · ✓ done 15:42` |
| `unicode-shapes` | `◆ 42.5 tok/s · ◌ 1.2s · ◉ 29.7s · ▲ 567 · ▼ 1.2K · ▤ r 12.3K · ▮ 4.3s×1 · $3.60/M · ■ done 15:42` |
| `unicode-light` | `» 42.5 tok/s · ⇢ 1.2s · ⊙ 29.7s · ⇡ 567 · ⇣ 1.2K · ≣ r 12.3K · ⊘ 4.3s×1 · $3.60/M · √ done 15:42` |
| `emoji` | `⚡ 42.5 tok/s · 🎬 1.2s · 🕐 29.7s · 📥 567 · 📤 1.2K · 💾 r 12.3K · 💤 4.3s×1 · 💰 $3.60/M · 🏁 done 15:42` |
| `emoji-bold` | `🔥 42.5 tok/s · 🚦 1.2s · 🕒 29.7s · 🔼 567 · 🔽 1.2K · 📦 r 12.3K · 🛑 4.3s×1 · 💵 $3.60/M · 🎯 done 15:42` |
| `emoji-fun` | `🐇 42.5 tok/s · 🐣 1.2s · 🐢 29.7s · 👂 567 · 💬 1.2K · 🐘 r 12.3K · 🐌 4.3s×1 · 💸 $3.60/M · 🎉 done 15:42` |

The following 3 sets require a Nerd Font. `/turn-stats settings` previews each set.

| Icons | Speed | First token | Time | In | Out | Cache | Stall | Done |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `nerd` | speedometer | hourglass | clock | arrow up | arrow down | database | pause | check |
| `nerd-outline` | flash | stopwatch | clock | circled arrow up | circled arrow down | database | circled pause | circled check |
| `nerd-code` | dashboard | watch | history | arrow up | arrow down | database | pause | check |

## Timing and cost

**Speed** uses the time between chunks that contain tokens. It excludes time to first token, tool execution, stalls, and background requests such as cache warming.

- The first chunk and the first chunk after each stall have no measured generation time. The calculation excludes their estimated share of tokens.
- If most gaps reach `stallMs`, they count as generation time instead of stalls.
- When the provider reports reasoning tokens, speed uses the answer alone. If the answer is too short and reasoning streamed, the full stream provides a fallback estimate.
- TPS shows `—` for fewer than 5 chunks, less than 200 ms of generation, or rates above 10,000 tokens per second. It also shows `—` when the average gap falls below pi's delivery threshold (1 to 10 ms, measured at session start).

**Cost** uses the first available source in this order:

| `cost.source` | Source |
| --- | --- |
| `billed` | Actual charge reported by [another extension](#for-other-extensions) |
| `provider` | Cost reported by the provider |
| `list` | Model price in pi's catalog |
| `estimate` | Catalog price for a matching vendor, version, and tier. A family name like `opus` matches the latest Opus. |

Local and `:free` models skip estimates. Without token counts, ACP turns have no rate or estimate.

## Performance

pi waits for the extension to process each chunk. The extension tracks timing without storing the response text. Measurements on `x86_64` Linux with pi 0.13.35:

| Metric | Result |
| --- | --- |
| Memory | 0.9 MB private, 6 MB with the shared binary |
| CPU per chunk | About 0.2 ms in the extension and 0.8 ms in pi |
| 30 chunks per second | About 3% of one core while the model streams |
| Latency | No measurable delay during normal streaming. About 0.45 ms per chunk when the entire response arrives at once. |
| Idle | No polling or background sampling |

`"measure": "off"` keeps total time, token usage, and cost. Run `/reload` if the session already subscribed to stream events.

`provider_stream_event` sends only the new chunk. Cursor and custom providers without raw events use `message_update`, which resends the response so far with every chunk. This slows down long replies. For custom providers, the fallback starts on the second turn.

ACP agents can include an entire run in one response. Setting `measure` to `"all"` enables timing for those responses. Pauses can include tool calls, so the banner omits ACP stall counts and durations.

## For other extensions

After each turn, `turn-stats` emits `turn:telemetry` on `pi.events` and saves the same data in the session, even with banners off:

```json
{
  "model": { "provider": "anthropic", "modelId": "claude-opus-4-6" },
  "tokens": { "input": 567, "output": 1234, "cacheRead": 0, "cacheWrite": 0, "reasoning": 0, "total": 1801 },
  "timing": { "ttftMs": 1234.5, "totalMs": 29700, "generationMs": 28400, "streamMs": 27100, "stallMs": 4300, "stallCount": 1, "messageCount": 1 },
  "tps": 42.5,
  "cost": { "input": 0.002835, "output": 0.03085, "cacheRead": 0, "cacheWrite": 0, "total": 0.033685, "source": "list" },
  "rateUsdPerMTokens": 18.7,
  "timestamp": 1798398242815
}
```

`tps`, `timing.ttftMs`, `timing.streamMs`, `cost`, and `rateUsdPerMTokens` can be `null`. `generationMs` is the time of the whole request.

To report the actual charge, emit `turn:billed-cost` from your `turn_end` handler with the event's `turnIndex`, for example `{ "turnIndex": 0, "costUsd": 0.0123 }`.

If the charge arrives after the turn is recorded, `turn-stats` saves and emits an updated entry with the same `timestamp`. Exports keep the latest entry.

## Session entries

`turn-stats` stores each turn as a `tps` entry. On resume or after `/tree`, it restores the latest stats on the current branch. Older entries with only a `message` field display the saved banner text.

## Tests

`cargo test -p pi-ext-turn-stats` runs unit and protocol tests. Set `PI_BIN` to the pi executable to run both end-to-end tests against that version.
