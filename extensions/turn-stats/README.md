# turn-stats

Created 2026-12-27. Last updated 2026-12-27.

Shows how fast the model was and what it cost, after each turn:

```text
TPS 42.5 tok/s · TTFT 1.2s · 29.7s · in 567 · out 1.2K · stall 4.3s×1 · $3.60/M
```

```sh
pi install marketplace:turn-stats
```

A turn is one model response and the tools it calls. A run is all turns from your prompt until the agent is done. When a run has several turns, the last banner adds them up: `… · 4 turns · done 15:42`.

| Field | Shows |
| --- | --- |
| `tps` | Tokens per second while the model generates. `—` when the chunks do not show it, for example when they arrive all at once. |
| `ttft` | Time from the request to the first token |
| `time` | Total time, with tools |
| `in`, `out` | Input and output tokens: `567`, `1.2K`, `1.5M`, `1.2B` |
| `cache` | Tokens read from and written to the cache |
| `stall` | Time and number of pauses of 500 ms or more |
| `rate` | USD per million tokens, over all tokens of the turn. `~` marks an estimate. |
| `cost` | USD of the turn (off by default) |
| `model` | Model id (off by default) |

A field without a value is left out, for example `cache` without cache use, or `tps` when nothing was timed.

## Commands

| Command | Action |
| --- | --- |
| `/turn-stats` | Shows every number of the last turn. |
| `/turn-stats settings` | Opens a menu for the settings. It uses only select dialogs, so it works in the TUI, Paseo, and ACP clients. Outside the TUI it changes the `remote` keys. |
| `/turn-export [type] [--full]` | Writes the session's custom entries as JSONL to `~/.cache/pi-turn-stats/` (or `$XDG_CACHE_HOME`). |

`/turn-export` covers the current branch, and with `--full` all branches. `type` picks one entry type: `tps` for the stats, the type of another extension, or a type of pi such as `message`. Model changes and branch summaries are always included. Each entry points to its closest exported ancestor, so the file is a complete tree and opens in viewers such as [pi-tps-web](https://github.com/monotykamary/pi-tps-web). On macOS and Linux, only you can read the file.

## Settings

`<agentDir>/ext/turn-stats.json`, then `<cwd>/.pi/ext/turn-stats.json` (project keys win). A change applies from the next prompt on.

| Key | Default | Use |
| --- | --- | --- |
| `show` | `"turns"` | `"turns"`, `"idle"` (once per run, when the agent is done), or `"off"`. Stats are recorded in every case. |
| `every` | `1` | With `"turns"`: one banner for this many turns, with their sum |
| `style` | `"line"` | See below |
| `icons` | `"none"` | `"none"` or an icon set, see below |
| `fields` | `["tps", "ttft", "time", "in", "out", "cache", "stall", "rate"]` | The fields and their order |
| `placement` | `"chat"` | `"chat"` (a notification), `"popup"` (a line above the editor that goes away, TUI only), or `"status"` (the status line) |
| `popupSeconds` | `8` | How long a popup stays |
| `done` | `true` | Add `done` and the local time when the agent is done. Cancelled runs do not get it. |
| `timestamps` | `false` | Start every banner with the date and time, also those of cancelled runs |
| `clock` | `"24h"` | `"24h"` or `"12h"` |
| `restore` | `true` | Show the last stats again after a resume and after `/tree` |
| `stallMs` | `500` | A pause of at least this many milliseconds is a stall; 100 or more |
| `measure` | `"models"` | What is timed chunk by chunk: `"models"`, `"all"` (also ACP agents), or `"off"` (no speed, first token, or stalls). See [What it costs](#what-it-costs). |
| `remote` | `{}` | The keys from `show` to `restore`, except `popupSeconds`, for RPC and ACP clients |

A client such as Paseo or Zed keeps every notification in its timeline. So `remote.show` is `"idle"` and `remote.restore` is `false` unless you set them. `remote.icons` is `"none"` unless you set it, because a client may not have the fonts of your terminal. The other `remote` keys start from the values above. pi does not tell an extension whether the client uses RPC or ACP, so both share these keys. ACP clients show `"chat"` as a message and ignore `"status"`.

```json
{
  "style": "color",
  "placement": "popup",
  "remote": { "show": "turns", "every": 5, "style": "compact" }
}
```

| Style | Example |
| --- | --- |
| `line` | `TPS 42.5 tok/s · TTFT 1.2s · 29.7s · in 567 · out 1.2K · $3.60/M` |
| `color` | `line` in the colors of your theme. Without the TUI it is `line`. |
| `compact` | `42.5 t/s  ⇥1.2s  29.7s  ↑567  ↓1.2K  $3.60/M` |
| `words` | `42.5 tokens/s, first token after 1.2s, total 29.7s, 567 in, 1.2K out, $3.60 per million tokens` |
| `ascii` | `TPS 42.5 tok/s \| TTFT 1.2s \| 29.7s \| in 567 \| out 1.2K \| $3.60/M` |

`icons` puts icons in place of the labels, in every style except `ascii`. `words` keeps its words after the icon. With `none`, `compact` still has its own signs.

| Icons | Example with `line` |
| --- | --- |
| `unicode` | `↯ 42.5 tok/s · ⇥ 1.2s · ◷ 29.7s · ↑ 567 · ↓ 1.2K · ≡ r 12.3K · ‖ 4.3s×1 · $3.60/M · ✓ done 15:42` |
| `unicode-shapes` | `◆ 42.5 tok/s · ◌ 1.2s · ◉ 29.7s · ▲ 567 · ▼ 1.2K · ▤ r 12.3K · ▮ 4.3s×1 · $3.60/M · ■ done 15:42` |
| `unicode-light` | `» 42.5 tok/s · ⇢ 1.2s · ⊙ 29.7s · ⇡ 567 · ⇣ 1.2K · ≣ r 12.3K · ⊘ 4.3s×1 · $3.60/M · √ done 15:42` |
| `emoji` | `⚡ 42.5 tok/s · 🎬 1.2s · 🕐 29.7s · 📥 567 · 📤 1.2K · 💾 r 12.3K · 💤 4.3s×1 · 💰 $3.60/M · 🏁 done 15:42` |
| `emoji-bold` | `🔥 42.5 tok/s · 🚦 1.2s · 🕒 29.7s · 🔼 567 · 🔽 1.2K · 📦 r 12.3K · 🛑 4.3s×1 · 💵 $3.60/M · 🎯 done 15:42` |
| `emoji-fun` | `🐇 42.5 tok/s · 🐣 1.2s · 🐢 29.7s · 👂 567 · 💬 1.2K · 🐘 r 12.3K · 🐌 4.3s×1 · 💸 $3.60/M · 🎉 done 15:42` |

These sets need a [Nerd Font](https://www.nerdfonts.com) in your terminal. The settings menu shows a preview of every set.

| Icons | Speed | First token | Time | In | Out | Cache | Stall | Done |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `nerd` | speedometer | hourglass | clock | arrow up | arrow down | database | pause | check |
| `nerd-outline` | flash | stopwatch | clock | circled arrow up | circled arrow down | database | circled pause | circled check |
| `nerd-code` (from VS Code) | dashboard | watch | history | arrow up | arrow down | database | pause | check |

## How the numbers are made

**Speed.** The extension notes the time of each chunk that carries tokens. The speed is the tokens divided by the time between chunks. Time to first token, tools, and stalls are not part of it.

- The first chunk, and the first one after a stall, came from time that is not measured. Their share of the tokens is left out.
- Only the response counts, not other requests of pi in the same turn, such as cache warming while a tool runs.
- When most gaps are longer than `stallMs`, the model is slow and nothing counts as a stall.
- When the provider reports reasoning tokens, only the answer is measured, because providers hide or shorten the thinking. If the answer is too short, the whole stream gives a lower bound.
- The speed is `—` with fewer than 5 chunks, with less than 200 ms of generation, above 10,000 tokens per second, or when chunks arrive about as fast as pi can pass them on. That last limit is measured at the start of the session, and is between 1 and 10 ms.

**Cost.** The first source that has a cost counts:

| `cost.source` | Source |
| --- | --- |
| `billed` | Another extension reported the bill, see [For other extensions](#for-other-extensions) |
| `provider` | The provider sent the cost with the response |
| `list` | pi's list price of the model |
| `estimate` | For a model without a price, such as one of an ACP agent: the list price of the model in pi's catalog with the same vendor, version, and tier in its name. `opus` alone takes the newest Opus. |

Local models and `:free` models get no estimate. Some ACP agents do not report token counts. Their turns have no rate and no estimate.

## What it costs

pi sends each chunk to the extension and waits for the reply. The extension keeps no text and stores nothing per chunk. Measured with pi 0.13.35 on `x86_64` Linux:

| | |
| --- | --- |
| Memory of the extension | 0.9 MB private, 6 MB with the shared binary |
| CPU per chunk | About 0.2 ms in the extension and 0.8 ms in pi |
| 30 chunks per second | About 3% of one core while the model streams |
| Time | None in a normal stream, because the work fits between the chunks. A reply that arrives all at once takes about 0.45 ms longer for each chunk. |
| Idle | None: no timers and no polling |

Most of this is pi's work to pass on each chunk. With `"measure": "off"`, pi sends no chunks, and the banner has the total time, tokens, and cost. If chunks were already on in a session, the change needs `/reload`.

Providers without `provider_stream_event` can only be timed with `message_update`. With that event, pi sends the whole reply so far with each chunk, so long replies get slow. The extension uses it for Cursor and for custom providers, from the second turn on. ACP agents write a whole run into one long reply, so they are not timed unless `measure` is `"all"`. Then pauses are left out of the speed but not shown as stalls, because the agent runs its tools in them.

## For other extensions

After each turn, the extension sends `turn:telemetry` on `pi.events`, also when banners are off. The session entry has the same data:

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

An extension that knows the real bill sends `turn:billed-cost` with `{ "turnIndex": 0, "costUsd": 0.0123 }` from its `turn_end` handler, with the `turnIndex` of the event. `neuralwatt:turn-energy` of [pi-neuralwatt-provider](https://github.com/monotykamary/pi-neuralwatt-provider) works too. If the bill arrives after the turn was recorded, the extension writes and sends the turn again with the same `timestamp`, and exports keep the last one.

## Compared to pi-tps

The banner and the data follow [`@monotykamary/pi-tps`](https://github.com/monotykamary/pi-tps) 1.3.21 (MIT). No code was copied. Entries have the same type, `tps`, and the same fields, so sessions of one restore in the other, also those of old pi-tps versions that hold only the text. Use one of the two, or each turn is recorded twice.

These parts differ: the names of the commands and the event, `—` where pi-tps shows a rate that includes the first token, no speed cap for tool calls, no `/session-export`, and an export that does not open the folder.

## Tests

`cargo test -p pi-ext-turn-stats` runs unit tests (timing of even, stalled, slow, and bursty streams, the raw events of each API, prices, styles, exports, settings), protocol tests against an in-memory host, and two tests under the real pi binary.
