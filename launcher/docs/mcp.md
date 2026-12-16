# Kelvaroq MCP server

Français : [mcp.fr.md](mcp.fr.md)

## What it is

`kelvaroq-cli mcp` starts a local MCP server for an AI client.

- Transport: standard input and output only. One JSON-RPC 2.0 message per line. The server's own log goes to standard
  error.
- No network: the server opens no listener and no socket. A test of the source code forbids it.
- Protocol versions, newest first: `2025-06-18`, `2025-03-26`, `2024-11-05`. A client that asks for another one gets
  the newest.
- No state of its own. Every tool runs one command of the launcher: `Kelvaroq.exe --cli <command> --json --origin
  agent`. The launcher is the `Kelvaroq.exe` beside `kelvaroq-cli.exe`, never one found elsewhere.
- The launcher is started with a cleaned environment: `KELVAROQ_*`, `BENCHMARK_*`, `COR_*`, `CORECLR_*`, `DOTNET_*` and
  `__COMPAT_LAYER` are removed.
- The server opens no file. The launcher reads only the Kelvaroq folder (`%APPDATA%\Kelvaroq`). Ids are checked before any path is made, links are
  refused, and the player's folders are masked in what the AI receives (`%KELVAROQ%`, `%LOCALAPPDATA%`, `%APPDATA%`,
  `%USERPROFILE%`).

The command line behind each tool is documented in [cli.md](cli.md).
Offline release notes (`kelvaroq-cli changelog`) are available only from the command line.

## Install

1. In Kelvaroq, turn on Settings › AI agents › Allow AI agents. It is off until you turn it on. The variable
   `KELVAROQ_MCP=0` closes the page, the server and every agent command (`agent_unavailable`), a choice already saved
   included.
2. Print the configuration for your client:

   ```
   kelvaroq-cli mcp --print-config claude-desktop
   kelvaroq-cli mcp --print-config claude-code
   kelvaroq-cli mcp --print-config generic
   ```

   The Connect an AI section of the page has one button for each: Claude Desktop, Claude Code, Other client. Each
   copies the configuration.
3. Paste it into the client. The path is that of the `kelvaroq-cli.exe` that printed it. With
   `C:\Program Files\Kelvaroq\kelvaroq-cli.exe`:

`claude-desktop`:

```json
{
  "mcpServers": {
    "kelvaroq": {
      "args": [
        "mcp"
      ],
      "command": "C:\\Program Files\\Kelvaroq\\kelvaroq-cli.exe"
    }
  }
}
```

`claude-code`:

```
claude mcp add kelvaroq -- "C:\Program Files\Kelvaroq\kelvaroq-cli.exe" mcp
```

`generic`:

```json
{
  "args": [
    "mcp"
  ],
  "command": "C:\\Program Files\\Kelvaroq\\kelvaroq-cli.exe",
  "name": "kelvaroq",
  "transport": "stdio"
}
```

## What the player keeps

The guards are in the launcher, not in the AI client. The client's own confirmation never counts.

- Off by default. Without Allow AI agents, every job and every read is refused (`agent_disabled`); only the schema answers.
- Before every job and every change, Kelvaroq asks the player in its own dialog: a benchmark, a preparation, a settings
  change, a restore of the settings, a profile saved, replaced or deleted. The dialog shows the game, the
  settings changed, the profile replaced or deleted with its settings, the games and minutes, and that the game takes
  the screen. Refuse is the default. No answer in 120 s is a refusal (`consent_timeout`, code 7). What happens is what
  the dialog showed: a profile that changed (or appeared) after the question is left as it is (`consent_refused`).
- Each operation is classed once, in the launcher: a read changes none of the player's data (it writes only in `agent\`:
  its audit line, a capture's copy), and a change never runs as a read.
- Refused without a question: the PC runs on its battery, a program is in full screen, the Windows session is locked,
  the processor is more than 15 % busy elsewhere, or a heavy instrumentation variable is set in the environment.
- Bounds of a job: 24 games and 90 minutes at most, the throwaway game and the references counted. The player can lower
  both in the page (down to 1 game and 10 minutes). In the settings file, `agentGames` and `agentMinutes` at 0 (never
  chosen) mean this default, 24 games and 90 minutes; a value under 10 minutes counts as 10. A game whose end would pass the bounds does not start; the job
  stops at the bound itself, a game under way ended as Esc ends it.
- During the job, a banner shows the step and the minutes left, and offers Stop. Opening Kelvaroq asks whether to stop
  the job (Stop and open, Let it finish). A game started from Steam stops the job (`player_wants_to_play`).
- Every agent command is written in `agent\audit.jsonl`: the command, its arguments in short (option names, ids,
  numbers, setting keys and offered values; any other word as `<text>`), the consent's answer, the exit code, the time it took. The page shows it as the Journal.

Two risks remain.

- An agent that controls the desktop (a computer-use agent, for example) can click the consent dialog itself. The
  dialog protects against an agent that only talks to the MCP server, not against one that also drives the screen.
- With Show the captures to the agent on, the captures the AI looks at go to the AI's provider.

## Tools

Every input schema is closed (`additionalProperties: false`). The server checks every input against its declaration
before any call: keys known, ids of their pattern, numbers within their bounds, words from their list. An invalid
input returns an error result with code 2 and runs nothing.

Kind: read, write (changes the agent's own files or the game's settings), job (starts a long task, see below).
Consent: the player is asked in Kelvaroq.

| Tool | What it does | Kind | Consent |
| --- | --- | --- | --- |
| `get_config` | This PC as the engine needs it: cards, processor, memory, Windows, displays, power; what the engine saw of each game. | read | no |
| `list_games` | The library: number, title, console, shaders' state. | read | no |
| `get_status` | What runs now and each game's shaders, `prep_incomplete`, the welcome screens passed. | read | no |
| `get_settings_reference` | The settings' catalogue: keys, values, default, constraints. | read | no |
| `get_game_settings` | A game's settings in effect, refused values, settings imposed by a variable. | read | no |
| `validate_settings` | Checks settings against the catalogue and its constraints; writes nothing to the game. | read | no |
| `profile_save` | Saves an agent profile (`agent\profiles`, apart from the player's presets). | write | yes |
| `profile_list` | The agent's profiles. | read | no |
| `profile_delete` | Deletes one of the agent's profiles, never a preset of the player's. | write | yes |
| `profile_apply_to_game` | Writes a profile into the game's own settings after a backup. | job | yes |
| `profile_restore_game` | Puts back the settings as they were before the profile (latest backup). | job | yes |
| `prep_start` | Prepares a game's shaders (`essential` or `complete`). | job | yes |
| `bench_plan` | The plan of a benchmark job without playing it: games, skipped combinations with their reason, minutes. A combination the base's own settings make impossible (`taa` 0 with DLSS or FSR) is skipped with a reason naming the base's value and the `set` that measures it. | read | no |
| `bench_start` | Starts a benchmark job. | job | yes |
| `job_status` | A job's state, step, code and reason, with its last events. | read | no |
| `job_wait` | Waits for a job's next events, up to 50 s. | read | no |
| `job_stop` | Stops this session's job under way; its game ends as Esc ends it. | write | no |
| `list_results` | The benchmark results, newest first, with their marks and `zones` (each zone flown: `zone`, `fps`, `low1`, `over100`, `worst`). Ids are `run:<yyyyMMdd-HHmmss>[-<suffix>]`, the suffix up to 32 lower-case letters and digits (a window run's 32 hex digits). | read | no |
| `get_result` | A run's results, settings applied, marks, pipelines and captures counted. | read | no |
| `compare_results` | Two runs compared; refused when not comparable; a difference only beyond the known noise. | read | no |
| `get_frames` | A run's frame times by slices, stutters, clocks; frames paged with `offset` and `limit`. Each list holds 500 items at most by default (`most`, 10 to 3000): slices merged into wider ones (`step_ms` says the width), stutters, clocks and probe cut, what was left out counted in `truncated`. | read | no |
| `list_shots` | A run's captures: name, zone, hour, point. | read | no |
| `get_shot` | One capture as an image. | read | see Images |
| `compare_shots` | Two runs' captures paired, as images. | read | see Images |
| `list_sessions` | The measured sessions ("Measure this game"). | read | no |
| `get_session` | A measured session's figures by minute. | read | no |

Notes:

- `send_preview` and `send_results` are still listed by the server and always refused: both answer an error of code 2,
  without `reason_id`, with the message "Sending results was removed in test.46: results stay on this PC."
- `profile_save` (it may replace a profile), `profile_delete`, `profile_apply_to_game`, `profile_restore_game` and
  `job_stop` carry the destructive hint. A change waits for the player's answer:
  the server gives it 150 s before it gives up.
- `job_stop` declares a required `job_id`. The server runs the launcher's `stop --job`: only that job, and only when
  this session started it. `job_status` and `job_wait` read a job of this session only (`not_found` otherwise).
- The server itself reads and writes no file: every answer comes from the launcher, settings go on its standard input,
  captures come inline. Each server has its own session token, given with every command.

## Long tasks

A job runs in the launcher, not in the server: it goes on if the client closes, within its bounds.

1. `bench_start`, `prep_start`, `profile_apply_to_game` or `profile_restore_game` starts the launcher command with a
   job id (`job:<date>-<time>-<hex>`) and waits at most 45 s for the answer of the player, the window stepping aside
   and the first game. It returns `{job_id, state, plan, eta_s}`: `plan` holds the number of games, the references, the
   combinations and the skipped ones; `eta_s` is the estimated time in seconds.
2. State `asking`: the player has not answered yet. The message says the player is refused after 120 s without an
   answer. Follow with `job_wait`.
3. `job_wait` (`job_id`, `cursor`, `timeout_s` up to 50) returns the events after the cursor, the next cursor and the
   state. Call it again with the new cursor until the state is `done`, `interrupted`, `failed` or `refused`. When the
   client gives a `progressToken`, the server also sends `notifications/progress` for each game or progress event.
4. `job_status` gives the state and the last five events at any time.
5. `job_stop` stops this session's job under way.
6. One engine on the card at a time. A second client that starts a job while one runs gets code 4 (`engine_running` or
   `window_busy`).

If the launcher refuses at the start, the error result carries `job_id`, `code`, `reason_id` and `message`.

## Images

`get_shot` returns one capture as a JPEG. Width: 1280 px by default, 1568 at most, from the 1920 px original. `crop` is
`[x, y, w, h]` in the original's pixels.

`compare_shots` pairs two runs' captures by zone, hour and point and returns two pairs a call, so 4 images at most.
`pair` is the index of the first pair to show (default 0); call again with a higher index for the next ones. Each
image is labelled with its run, name, zone, hour and point.

Both tools work only when the player turned on Show the captures to the agent. Otherwise the result is code 7,
`consent_refused`. The same applies to the capture resource.

## Resources and prompts

Resources:

| URI | Content |
| --- | --- |
| `kelvaroq://reference/settings.md` | Every setting, its values, when it applies, its constraints. |
| `kelvaroq://reference/variables.md` | The engine's variables an agent may set: none in this version. |
| `kelvaroq://reference/schema.json` | Every JSON line's keys, exit codes, reasons, constraints. |
| `kelvaroq://config` | This PC. |
| `kelvaroq://runs` | The results. |

Resource templates:

| URI template | Content |
| --- | --- |
| `kelvaroq://games/{n}/capabilities` | What the engine saw of a game. |
| `kelvaroq://games/{n}/settings` | A game's settings. |
| `kelvaroq://runs/{id}/results` | A run's results. |
| `kelvaroq://runs/{id}/frames.csv?offset={offset}&limit={limit}` | A run's frames, pages of 5000 lines at most. |
| `kelvaroq://runs/{id}/shots/{name}` | A capture, with the player's permission. |
| `kelvaroq://sweeps/{id}` | A sweep or a matrix. |
| `kelvaroq://jobs/{id}/log` | A job's events (NDJSON). |

Prompts:

| Prompt | Arguments | Goal |
| --- | --- | --- |
| `optimize_for_fps` | `game`, `target_fps` | Find the best-looking settings that hold a frame rate on this PC. |
| `compare_profiles` | `game`, `a`, `b` | Measure two profiles against each other, with the noise measured. |
| `inspect_captures` | `a`, `b` | Compare two runs' captures and say what changed in the picture. |

Rules every prompt repeats:

1. Read `get_status` first: the game must be prepared (`prep_incomplete` false) and past its welcome screens.
2. Plan with `bench_plan` before `bench_start`, within the bounds (24 games and 90 minutes by default, 0 in the player's settings meaning this default, or the player's lower ones).
3. The first game of a job is a throwaway, never measured. Keep it.
4. A difference counts only beyond the noise the references measured. `unknown` with reason `drift` means the PC
   changed during the job: do not conclude.
5. Never call a setting without effect before comparing its captures with `compare_shots`.
6. The player is asked before every job: wait with `job_wait`, never retry a refusal (code 7).

## Errors

A failed tool returns `isError: true` and a result `{code, reason_id, message}`. The code is the launcher's exit code.
An agent reads `reason_id`, not the message. The server's own checks return code 2 with no `reason_id`.

| Code | Meaning |
| --- | --- |
| 0 | done |
| 1 | failed |
| 2 | wrong arguments, or an unknown profile |
| 3 | game, run, capture or profile not found |
| 4 | busy: an engine runs, the window is busy, the player is in full screen, or the PC is busy elsewhere |
| 5 | interrupted: stopped, a start from Steam, the job's bounds |
| 6 | refused: cannot run here, agents off, not comparable |
| 7 | consent missing or refused: the player's dialog, or captures not allowed |
| 8 | quota reached |

The list of `reason_id` values is in [cli.md](cli.md), section "Errors and reasons". Protocol errors use JSON-RPC
codes: -32700 (parse error), -32600 (invalid request, batches), -32601 (unknown method), -32602 (unknown tool or bad
parameters), -32603 (the launcher could not be run), -32002 (resource not found), -32003 (capture refused).

## Example session

1. `get_status` with `game: 1`: check that the shaders are `ready`, `prep_incomplete` is false and the welcome screens
   are passed. If not, `prep_start`, then `job_wait`.
2. `bench_plan` with `game: 1`, `factors: {"upscaler_mode": ["quality", "performance"]}`, `set: {"upscaler": "dlss"}`.
   Read the games, the skipped combinations and the minutes.
3. `bench_start` with the same arguments. It returns `{job_id, state: "asking", plan, eta_s}`. The player answers in
   Kelvaroq.
4. `job_wait` with the `job_id` and `cursor: 0`. Repeat with the returned `cursor` until `state` is `done`.
5. `list_results`, then `get_result` for the matrix's id, and `compare_results` for two comparable runs. Trust a
   difference only beyond the noise.
6. `list_shots`, then `compare_shots` with the two run ids. If the player did not allow the captures, code 7 comes
   back: say so and stop.
