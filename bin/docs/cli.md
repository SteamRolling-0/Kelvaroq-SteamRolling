# kelvaroq-cli: the launcher for scripts and agents

`kelvaroq-cli.exe`, beside `Kelvaroq.exe` in the package, runs the launcher's own work without its window: the same
library, preparation, games and benchmark, with text or JSON output and an exit code a script can trust. For the tools
available to AI agents through the local MCP server (`kelvaroq-cli mcp`), see [mcp.md](mcp.md).

- **One engine on the card at a time.** A command that starts an engine (`prepare`, `warmup`, `launch`, `bench`,
  `settings apply`) refuses (code 4) while an engine runs or the launcher's window is busy with a game, a preparation or
  a benchmark. An idle window steps aside for an AI agent's job, as for Steam, and opens again at its end.
- **Reads need no lock.** `list`, `config`, `status`, `schema`, `changelog`, `settings` (catalogue, `get`, `validate`), `profile`,
  `results`, `sessions`, `shots` and `stop` answer while the window is open or a game runs, and never start an engine.
  An agent's `list` gives each game's title and number, never its executable's path.
- Nothing else starts: no update, notice, tour, upload or background preparation.
- `kelvaroq-cli <command> --help [--lang en|fr]` prints the full help.

## Commands

| Command | What it does |
| --- | --- |
| `kelvaroq-cli list [--json]` | The library: number, title, console, shader state. |
| `kelvaroq-cli prepare <game> [--level essential\|complete] [--console C] [--json]` | Prepares the game's shaders. |
| `kelvaroq-cli warmup <game> [--console C] [--json]` | The complete preparation, as the launcher does it: on a new installation the hidden pass reads the game's shaders first, then Essential, then the rest. |
| `kelvaroq-cli launch <game> [--profile P] [--console C] [--json]` | Starts the game and waits for its end. |
| `kelvaroq-cli bench <game> [--zones 1,2\|all] [--warm] [--profile P] [--console C] [--json]` | The built-in benchmark: every zone, or those given; `--warm` flies them once first, unmeasured. |
| `kelvaroq-cli bench <game> --sweep <setting> [--values a,b] [--zones 1,2] [--reference-runs 1-5] [--profile P] [--console C] [--json]` | One short run for each value of a setting, against the reference (see "Sweep"). |
| `kelvaroq-cli bench <game> [--set k=v]... [--matrix M \| --matrix-file -] [options] [--json]` | A matrix of settings (see "Matrix"); `--matrix-file -` reads it on the standard input. |
| `kelvaroq-cli settings [--scope graphics\|title\|all] [--json]` | The settings' catalogue: keys, values, default, when each applies, the variable that overrides it, its constraints. |
| `kelvaroq-cli settings get <game> [--json]` | The game's values in effect, the values its file holds that the engine refuses, the settings a variable imposes. |
| `kelvaroq-cli settings validate - [--json]` | Settings on the standard input checked key by key: a preset, graphics.json's fields, or the catalogue's keys and values (and their constraints). |
| `kelvaroq-cli settings apply <game> --profile P [--json]` | Writes the profile into the game's own settings, after a backup in `agent\backups\`. The player allows it first in Kelvaroq's dialog. |
| `kelvaroq-cli settings restore <game> [--backup ID] [--json]` | Puts a backup back (the latest by default). The player allows it first. |
| `kelvaroq-cli config [--json]` | This PC: cards (VRAM, budget, driver and its date, Resizable BAR, GPU upload heaps, DXR, mesh shaders, SM 6.6), processor (cores, threads, 3D V-Cache), memory and page file, Windows, displays, hardware scheduling, power plan, battery; what the engine saw of each game (`capabilities.json`, filtered). |
| `kelvaroq-cli status [<game>] [--wait-prep [--timeout S]] [--json]` | What runs (an engine, the window and its state, an agent's job), each game's shaders (`ready`, `partial`, `building`, `needed`), `complete_left`, `prep_incomplete`, the welcome screens passed. `--wait-prep` waits for the game's preparation to end. |
| `kelvaroq-cli schema [--json]` | The keys of every JSON line, the exit codes, the `reason_id` values, the settings and their constraints. |
| `kelvaroq-cli changelog [version] [--lang CODE] [--json]` | Read one release's verified notes from the current channel's cache. |
| `kelvaroq-cli profile list \| show <name> \| save <name> (--from - \| --set k=v...) \| delete <name>` | The agents' profiles, in `agent\profiles\`, apart from the player's presets. Saving and deleting ask the player first. |
| `kelvaroq-cli results list [--limit N] \| show <id> [--detail full] \| compare <a> <b> \| frames <id> [--zone Z] [--step-ms 100] [--offset N --limit N]` | The benchmarks' results (see "Results"). |
| `kelvaroq-cli sessions list [--limit N] \| show <id>` | The measured sessions ("Measure this game"). |
| `kelvaroq-cli shots list <id> \| get <id> <name> [--max-width 1280] [--crop x,y,w,h] \| pair <a> <b>` | A run's captures (see "Captures"). |
| `kelvaroq-cli stop [--json]` | Stops the AI agent's job under way: it ends with code 5. |
| `kelvaroq-cli results csv <id> [--offset N] [--limit M] [--json]` | A page of the run's `frames.csv` (1000 lines at most), and where the next starts. |

- `<game>`: its number in `list`, its title, or the path of its executable.
- `<id>`: `run:<folder>`, `sweep:<folder>`, `sweep:<folder>/step-<n>`, `run:<folder>/run-<k>` (a series' run), as
  `results list` gives them; a capture is `shot:<folder>/<name>`, a job `job:<date>-<time>-<hex>`.
- `C`: `series-x` or `series-s` (default: the game's own console).
- `P` (`--profile`): a preset saved in the launcher (its name) or an agent's profile (its name), never a file: an
  exported preset goes in through Kelvaroq's Profiles, or as an agent's profile (`profile save NAME --from - < file.json`).
  For `launch` and `bench` it applies to a copy of the game's settings for this command only; only `settings apply`
  changes the game's own.
- No command reads a file named on its command line: settings, a profile or a matrix come on the standard input
  (`--from -`, `settings validate -`, `--matrix-file -`), 64 KB at most.
- The benchmark needs the game prepared (`prepare` or `warmup`) and launched once past its welcome screens.
- To stop a game or a benchmark, quit the game (Esc during a benchmark), or run `kelvaroq-cli stop` for an agent's job:
  the command ends with code 5.

## Offline release notes

```text
kelvaroq-cli changelog
kelvaroq-cli changelog 0.3.1-test.42 --lang fr --json
kelvaroq-cli changelog --help --lang en
```

`changelog` looks for the exact installed version. If that version is absent, it returns the first release in the cache
(newest first). An explicit version must match exactly. Use `X.Y.Z` or `X.Y.Z-test.N` without a leading `v`.
The command checks the signature and channel again on each read. It never downloads notes or writes the cache.
An agent-origin request passes the usual read checks, including the session requirement. The command is available
only on the CLI. The [MCP guide](mcp.md) lists the tools and resources available to agents.

Notes use the launcher's language unless you pass `--lang` with `en`, `fr`, `es`, `de`, `it`, `pt-BR` or `ru`.
Missing translations fall back to English, then to the first available translation. The text starts with the returned
version, date and actual language, followed by nonempty sections. The help is available in English and French.

`--json` emits a `changelog` event with `schema`, `command`, `version`, `date` (YYYY-MM-DD or null), `language`
(`und` for an unrecognized tag) and `groups`. Each of `new`, `improved`, `fixed` and `known` is an array of up to
40 entries of at most 400 characters each. Links are masked and lines containing path separators are omitted.
The final `result` event repeats the returned version. No highlights, images or signed envelope are included.

Profile access failures return 1. Invalid arguments return 2. A missing cache, an absent release or no usable notes
returns 3 (`not_found`).
An invalid signature, malformed cache or wrong channel returns 6 without notes. The same code covers an
oversized cache (`too_large`), a link (`outside_root`) or an invalid cached version (`bad_id`).
Set `KELVAROQ_CLI_CHANGELOG=0` to remove the command from the list, help and schema and reject it as unknown.
It is enabled by default.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | done |
| 1 | failed (the game crashed, a run failed, a sweep's game failed) |
| 2 | wrong arguments, or an unknown profile |
| 3 | game, run, capture, profile or release notes not found |
| 4 | busy: an engine runs, the launcher's window is busy, the player is in full screen, or the PC is busy elsewhere |
| 5 | interrupted (a preparation paused, a run or sweep stopped, `stop`, a start from Steam, the job's bounds) |
| 6 | refused (the benchmark cannot run here, a profile refused, a sweep that cannot tell anything, agents off) |
| 7 | consent missing or refused (the player's dialog, or "See the captures" off) |
| 8 | quota reached (no command gives it since sending was removed in test.46) |

## Errors and reasons

An error is one line: `{"event":"error","message":"...","reason_id":"..."}` with `--json` (`reason_id` only when the
refusal has one), else `kelvaroq: <message> [<reason_id>]` on standard error. An agent reads the `reason_id`, never the
message. The list is closed:

| reason_id | When |
| --- | --- |
| `agent_disabled` | AI agents are off (Settings › AI agents): every job and every read with `--origin agent`, the schema aside. |
| `agent_unavailable` | AI agents are closed on this PC (`KELVAROQ_MCP=0`). |
| `consent_refused` | The player refused, or did not allow agents to see the captures. |
| `consent_timeout` | No answer within 120 s: a refusal. |
| `on_battery` | The PC runs on its battery. |
| `player_busy_fullscreen` | A program is in full screen (a game, a presentation). |
| `session_locked` | The Windows session is locked. |
| `pc_busy` | The processor is more than 15 % busy elsewhere. |
| `window_busy` | The launcher's window is busy with a game or a benchmark: it does not step aside. |
| `prep_running` | A preparation is under way: wait with `status <game> --wait-prep`. |
| `engine_running` | An engine runs. |
| `prep_incomplete` | The game's preparation is not complete: an agent's benchmark waits for it. |
| `first_screens` | The game was never launched past its welcome screens. |
| `value_not_offered` | A value this PC or package does not offer (DLSS without an NVIDIA card, for instance). |
| `forbidden_variable` | An engine variable was given: none is offered to an agent. |
| `heavy_instrumentation` | A heavy instrumentation variable is set in the environment: it would measure itself. |
| `budget_exceeded` | The job would pass, or passed, its bounds (24 games, 90 min, or the player's lower ones). |
| `player_wants_to_play` | The player started a game from Steam: the job gave way. |
| `quota_local` | No command gives it since sending was removed (test.46). |
| `quota_server` | No command gives it since sending was removed (test.46). |
| `intake_refused` | No command gives it since sending was removed (test.46). |
| `intake_not_ready` | No command gives it since sending was removed (test.46). |
| `not_found` | No such run, capture, profile, session, game or cached release notes. |
| `bad_id` | Not an id of its kind. |
| `outside_root` | A path outside the Kelvaroq folder, or through a link. |
| `too_large` | A file over its cap (results 2 MB, an image 16 MB, an input 64 KB, a signed changelog 4 MiB). |
| `not_comparable` | Two runs of another route, save, version, driver, console or output. |
| `no_job` | No agent job under way. |
| `profile_changes_disabled` | `KELVAROQ_CLI_PROFILE_CHANGES=0`: profile and settings changes refused before any question. |
| `output_disabled` | `KELVAROQ_CLI_BENCH_OUTPUT=0`: `bench` and `launch --profile` refused. |
| `job_store_unavailable` | The job's folder could not be reserved in `agent\jobs` (30 jobs under way or a folder refused). |

## JSON (`--json`)

One JSON object a line on standard output, each with an `"event"`, the last one `result` (or `error`):
`start`, `progress`, `reading` and `read` (prepare and warmup: the hidden pass begins, then ends with its `status`
`done`, `paused` or `failed`, `seconds`, `pipelines`, the engine's `exit`), `started`, `step` (a sweep's game),
`game` (a matrix's game, and `list`'s games), `plan` (a matrix), `job` (an agent's job: its `job_id`), `warning`,
`notice` (the launcher's own message, in its language), `setting` (settings), `config`, `status`, `schema`, `changelog`, `run`
(results list), `session`, `shot`, `profile`, `result`, `error`. `start` and `result` carry `"schema": 1`: within it,
fields are added, never renamed, removed or given another meaning. `kelvaroq-cli schema --json` lists every line's keys.
Without `--json`, errors go to standard error. Redirected (a pipe, a file), both are UTF-8 without a byte-order mark.

**bench** result: `schema`, `command` (`"bench"`), `mode` (`"run"`), `game`, `console`, `profile`, `status`
(`complete`, `incomplete`, `failed`, `not_run`), `failure`, `failure_cause`, `folder`, `route`, `warmup_pass`, `zones`
(one object a zone: `zone`, `part`, then the figures), `overall` (the figures of all the zones measured).

Figures: `fps` (frames the game renders a second; frame generation's pictures left out), `low1` (the 1% low),
`p50`, `p95`, `p99` (frame time, ms), `over100` (frames over 100 ms), `worst` (ms), `samples`, `displayed` (pictures
shown a second with frame generation, else null). They are the benchmark's own statistics, the same as the window's results.

## Sweep: which settings change performance

`bench <game> --sweep <setting>` measures each value of one setting (`settings` lists them; `--values` keeps some,
`default` being the game's own):

1. The reference is the game's settings, or the profile's. Its own value is not swept: the reference measures it.
2. The games, in order: the reference, each value, the reference again (`--reference-runs 3` to `5` adds runs of it,
   spread between the values; `--reference-runs 1` runs it once, first: the changes come without a verdict). Each
   game starts cold, flies the zones (1 and 2 unless `--zones` says otherwise), with only that setting changed in its
   own copy of the settings.
3. The **noise** is measured, never assumed: the reference's spread over its complete runs, (max − min) / mean for
   `fps` and `low1`, max − min for `over100`. It needs two complete runs of the reference; with fewer, every verdict
   is `unknown`.
4. Each value's change from the reference's mean gives its `verdict`: `no_measurable_effect` when every change stays
   within the noise, `effect` when one goes beyond, `unknown` when its run or the noise is missing, `skipped` (with
   `reason`) when the engine would not take that value here, `not_run` when the sweep stopped before it.
5. `possibly_placebo` is true when every value measured is `no_measurable_effect`, false when one has an effect, null
   otherwise. Only performance is measured: compare pictures before calling a setting a placebo.

A sweep is refused (code 6) when the setting cannot apply under the reference (for instance `upscaler_mode` without
DLSS or FSR: give a `--profile` with one), or is imposed by an environment variable. Each game loads in about a minute
and a half: a sweep of three values (five games) takes about twenty minutes.

Result: `schema`, `command`, `mode` (`"sweep"`), `game`, `console`, `profile`, `setting`, `folder`, `zones`, `status`
(`done`, `interrupted`, `failed`), `reference` (`value`, `runs`, `complete`, `fps`, `low1`, `over100`, `noise`:
`fps_pct`, `low1_pct`, `over100`), `values` (one object a value: `value`, `status`, `fps`, `low1`, `over100`,
`displayed`, `fps_pct`, `low1_pct`, `over100_delta`, `verdict`, `reason`, `folder`), `possibly_placebo`. Each `step`
line has `step`, `steps`, `reference`, `value` and the run's fields of a bench result.

## Matrix: several settings in one job

`bench <game>` with `--set`, `--matrix` or `--matrix-file` plans a job of several games:

- **The base** is the game's settings (or the profile's), with each `--set key=value`. **The factors** are the
  settings whose values change: `--matrix "upscaler=dlss,fsr;upscaler_mode=quality,performance"`, or a JSON object
  (`{"upscaler":["dlss","fsr"]}`, or `{"factors":{...},"set":{...}}`). Keys are the catalogue's (graphics.json's own
  names are taken too: `dlss_mode`, `sharpen`); no engine variable is ever taken (`forbidden_variable`).
- **The constraints** are data (`settings --json`, `schema --json`, "requires"): `upscaler_mode` and
  `upscaler_sharpening` need DLSS or FSR; `render_scale` needs the custom upscaler mode; `frame_generator` needs frame
  generation; `reflex=off` is impossible with frame generation; `taa=0` is held at 1 under DLSS or FSR. A combination
  that breaks one, or that this PC does not offer, is skipped with its reason.
- `--strategy oat` (the default) changes one setting at a time from the base; `grid` plays every combination
  (bounded).
- `--order interleaved` (the default) plays the combinations in the order given; `random` shuffles them with a seed
  (`--seed N`, noted in the plan). Either way a **reference** (the base) opens the job, comes back after every four
  values and closes it: the noise and the drift are measured, never assumed. `--repeat N` plays each combination N
  times.
- `--throwaway auto|on|off`: the first game after a preparation, a driver or an engine change runs about 3 % slower.
  An agent's job always begins with a throwaway game, flown and never measured nor sent (it counts in the bounds). A
  player's script plays one with `auto` when the game's counter says so; with `off` its first run is marked
  `first_after_prep` and kept out of every comparison.
- `--shots default|all|off`: the captures (12 at most, as the engine takes them).
- `--dry-run` prints the plan (`plan` line: the games, what each changes, the skipped ones, `estimated_s`, about 4
  minutes a game) and plays nothing.
- **Bounds**: 24 games and 90 minutes at most a job (the player may lower both; `--max-games` lowers them for one
  job), the throwaway and the references counted. A plan over them is refused (`budget_exceeded`); a game whose end
  would pass them does not start; the job stops at the bound itself, a game under way ended as Esc ends it (code 5,
  `budget_exceeded`). A matrix may play the planned games and at most 2 replays of a measure the driver spoiled, within
  the player's cap; the consent dialog shows both numbers. A direct `--sweep` of more than 24 games is refused
  (`budget_exceeded`): narrow `--values`.
- **Resume**: `--resume sweep:<folder>` plays the games of a matrix not yet complete. It is a new job: an agent's asks
  the player again.
- A game whose driver took more than 0.5 core during its flights (`driver_busy`) is played again once, within the
  bounds. A game that waits for the player in the game (`needs_player`) is said, and stopped at the bounds.
- **Comparability**: each game's key is the route and its track, the save, the launcher's and the engine's versions,
  the card's driver, the console, the output and the measure's mode. A game of another key gets `unknown`
  (`not comparable`), never a verdict.
- **Drift**: when the references all move one way by more than twice their usual step, the PC changed while the job
  ran: every verdict is `unknown` with `reason: drift`.
- An agent's job measures without the panels (pure measure) and marks every run `origin: agent`, `automated: true`.

Result (`mode: "matrix"`): `schema`, `command`, `mode`, `game`, `console`, `profile`, `origin`, `automated`, `job_id`,
`id`, `folder`, `status`, `reason`, `games_played`, `reference` (its runs, figures and `noise`), `drift` (`fps_pct`,
`step_pct`, `monotonic`, `beyond_noise`, `references`), `comparable`, `values` (one object a combination: `changes`,
`runs`, `status`, the figures, `fps_pct`, `low1_pct`, `over100_delta`, `verdict`, `reason`, `ids`),
`possibly_placebo`. The matrix's folder holds `matrix.json` (the plan and each game's measure, written after each game),
and a folder a game, `step-<n>\`.

## Results

- `results list` gives every run, newest first, with its id, status, figures, `zones` (each zone flown: `zone`, `fps`,
  `low1`, `over100`, `worst`) and **marks**: `origin` (`window`,
  `cli` or `agent`), `automated` (a command line's run always is),
  `sweep` and `step`, `job_id`, `throwaway`, `first_after_prep`, `prep_incomplete`, `driver_busy`, `pc_busy`,
  `env_overrides`, `sendable`.
- `results show <id>` gives `results.json` (its summary; `--detail full`: all of it), the settings applied
  (`bench-settings.json`), the marks, `pipelines.jsonl` counted (its first lines with `--detail full`), the number of
  captures and the run's files. Paths are masked (`%KELVAROQ%`, `%USERPROFILE%`); a file over 2 MB is refused
  (`too_large`).
- `results frames <id>` reads the run's `frames.csv`: the frame times in slices of `--step-ms` (least, mean, most),
  a histogram, every stutter over 50 and 100 ms with its zone and phase, the card's clocks (`gpu-clocks.csv`) and the
  probe's lines (`probe.csv`) on the same clock (seconds from the first measured flight). `--zone` keeps one zone;
  `--limit N [--offset N]` pages the frames themselves (`next_offset`).
- `results compare <a> <b>` refuses two runs that are not comparable (code 6, `not_comparable`); otherwise it gives the
  changes and a verdict only beyond the known spread of two identical runs (1 % warm, 3 % cold). A sweep's or a
  matrix's own references measure the noise better.
- `sessions list|show` reads `sessions\<name>\session-results.json`.

## Captures

- `shots list <id>` lists the run's captures (`shots\shots.json`): `name` (`zone<Z>-<HH>h-q<K>`), `zone`, `pass`,
  `checkpoint`, `hour`, size.
- `shots get <id> <name> [--max-width 1280] [--crop x,y,w,h] [--inline]` writes a copy into `agent\view\` (1568 pixels
  wide at most; the crop is in the original's pixels, 1920 wide) and says its file name; with `--inline`, the copy comes
  in the answer (`data`, base64) and nothing is written.
- `shots pair <a> <b>` matches two runs' captures by zone, hour and point.
- `shots get` and `shots pair` work only when the player turned on "Show the captures to the agent", whatever runs the
  command (code 7 otherwise).

Every file the command line reads or writes stays in the launcher's folder (`benchmarks`, `sessions`, `games`,
`presets`, `agent`, `cli`): a path through a link, a junction, a share or a device, or with a part `..`, is refused
(`outside_root`) before anything is opened. A file is opened as itself, never through a link, and its final path, as
Windows resolves it, must be the one asked; a file with another name for its data (a hard link) is neither read nor
written; the folders written into are held open until the writing ends. A Kelvaroq folder that is itself a link has
no root: everything is refused.

Three switches, on by default: `KELVAROQ_CLI_CREATE_DIRS=0` makes no folder, `KELVAROQ_CLI_PROFILE_CHANGES=0` refuses
`profile save`, `profile delete`, `settings apply` and `settings restore` before any question, and
`KELVAROQ_CLI_BENCH_OUTPUT=0` refuses `bench` and `launch --profile`.

## AI agents

The MCP server passes the hidden `--origin agent` and its session's own `--owner`. Then:

- AI agents must be on in Settings › AI agents (off by default; `KELVAROQ_MCP=0`
  closes them): off, every command but `schema` is refused (`agent_disabled`), nothing read and nothing written.
- A session sees and stops its own jobs only: `status --job <id> [--cursor N] [--wait S]` (the job's state and its
  events after the cursor, waited for up to S seconds), `stop --job <id>`. The player's own `kelvaroq-cli stop` stops
  whatever job runs.
- Every job (a benchmark, a preparation, `settings apply`, `settings restore`) and every profile saved or deleted asks
  the player first in Kelvaroq's own dialog: the game, the settings changed (a profile's own, as shown, is what goes
  in), the games and minutes, and that the game takes the screen. Refuse is the default; no answer in
  120 s is a refusal (code 7).
- Refused without a question: on battery, a program in full screen, the session locked, the processor more than 15 %
  busy elsewhere, a heavy instrumentation variable in the environment.
- The engine's process never inherits the engine's own variables, the benchmark's, the .NET runtime's profilers or
  the compatibility layer.
- An idle launcher window steps aside (`agent\agent-run.request`, 20 s at most) and opens again on its page at the end; one
  busy with a game or a benchmark refuses (`window_busy`), one preparing refuses (`prep_running`).
- During the job a banner says the step, the minutes left and offers Stop (hidden while a flight is measured).
  Opening Kelvaroq asks whether to stop the job; a start from Steam stops it (`player_wants_to_play`).
- Every agent command is written in `agent\audit.jsonl`: the command, its arguments in short (option names, ids,
  numbers, setting keys and offered values; any other word as `<text>`), the consent's answer, the exit code, the time it took. Settings › AI agents shows it.

## Files

Results stay in the launcher's folder, `%APPDATA%\Kelvaroq\benchmarks\`: a run in `<date>\` (its `results.json`, as
the window's, its `frames.csv`, `cli-marks.json` for a command line's run), a sweep in `<date>-sweep\` (`sweep.json`,
and a folder a game, `step-<n>\`), a matrix in `<date>-sweep\` too (`matrix.json`). The agents' own folder is
`%APPDATA%\Kelvaroq\agent\`: `profiles\`, `backups\`, `view\`, `jobs\` (the 30 newest), `audit.jsonl`; the command line's own
work in `cli\`, removed after.

## Examples

```
kelvaroq-cli list --json
kelvaroq-cli status 1 --wait-prep --timeout 3600
kelvaroq-cli warmup 1
kelvaroq-cli bench 1 --zones 1,2 --json
kelvaroq-cli bench 1 --sweep reflex --json
kelvaroq-cli bench 1 --sweep upscaler_mode --values "performance,ultra performance" --profile "4K RT" --reference-runs 3
kelvaroq-cli bench 1 --set upscaler=dlss --matrix "upscaler_mode=quality,balanced,performance" --dry-run --json
kelvaroq-cli results frames run:20261209-120000 --zone 2 --step-ms 250 --json
kelvaroq-cli shots get run:20261209-120000 zone2-12h-q1 --crop 640,360,640,360
```
