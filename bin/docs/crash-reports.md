# Logs and crash reports

Find the logs, read what the launcher says after a stop, and save a report you can share if you wish.

## Where the logs are

Everything is in `%APPDATA%\Kelvaroq`: Settings › Diagnostics › **Logs folder** › **Open**.

| File | Content |
| --- | --- |
| `session.log` | the engine's output during the last game |
| `session-previous.log` | the same, for the game before |
| `engine.log`, `engine.*.log` | the engine's own log, and its four earlier sessions |
| `launcher.log` | the launcher: its starts, the games it launched, what it changed |
| `precompile.log`, `precompile-engine.log` | the Warm-up: its results and the engine's messages |
| `crash-<date>.txt` | the engine's crash report, one per abnormal stop |
| `crash-<date>.dmp` | the memory snapshot of that stop |
| `launcher-crash-<date>.txt` | the launcher's own crash report |
| `benchmarks\<date>\` | each benchmark run, with the benchmark's and ScriptHook's logs |

The 20 most recent crash reports are kept, each with its snapshot; older ones are deleted. Saves, caches and mods live in `%LOCALAPPDATA%\Kelvaroq`.

## Diagnostics settings

Settings › **Diagnostics**:

| Setting | What it does |
| --- | --- |
| **Export diagnostics** | opens **Create a diagnostics report**: the same parts as below, saved as a ZIP that stays on this PC |
| **Session log** | keeps the last two games' logs, for crash reports. On by default |
| **Journal window** | opens the Journal with each game. Off by default; **Open** shows it now |
| **Detailed graphics card diagnostics** | for lost graphics cards: the report then says what the card was doing. Slower; off by default |
| **Logs folder** | **Open** shows `%APPDATA%\Kelvaroq` |
| **Clear the logs** | deletes the logs and crash reports; settings, saves and caches stay |

From a command prompt, `Kelvaroq.exe --dump-logs [folder]` saves the diagnostics without opening the window.

## Journal window

The engine's lines, live during a game, in the launcher's theme and language.

- Each line: its local time, its level in colour (Info, Warnings, Errors), its short source and its text.
- By default, the essentials: shader preparation, mods and script hooks loaded, settings applied, the game's window and screen, warnings and errors. **Technical details** adds each second's frame figures, each replaced shader and the engine's start table.
- The filters by level, the search (Ctrl+F), **Copy** (the selection, else the lines shown), **Save…** (every line, as text), the logs folder and **Pause scrolling**. Scrolling up pauses it too.
- Its head says where the game stands: **Preparing shaders** N / M, **Starting…**, **In game**, **Stopped (code N)** with the reason.
- Outside a game, **Open** shows the last session (`session.log`). **Playing**, on the Play button, opens it in one click.
- An error opens it by itself: minimized while the game shows, in front when the game stops on an error.

The raw log stays in `session.log`.

## "The game stopped"

When a game ends with a code other than 0, the launcher opens a panel.

- The game, how long it ran, and the exit code.
- The cause in plain words, then the engine's own sentence ("Report: …") and the crash report's path.
- **Relaunch**, **Open the report**, **Copy a summary** (versions, cause, code and duration: no path, no name), **Logs folder**.
- "Your saves from before this session are kept in Save history."
- **End of the engine log**: the last lines of `session.log`.
- The parts of a report to save: see [Report an issue](#report-an-issue).

| Exit code | The cause, as the panel says it |
| --- | --- |
| 0 | the game closed normally. |
| 1 | the engine could not start: a file or folder is missing or refused. |
| 2 | this PC or this version of Windows does not suit the engine. |
| 3 | the engine crashed on an unexpected error. |
| 4 | the graphics card was removed by the driver. |
| 5 | the game stopped responding and was closed. |
| 6 | the PC ran out of memory (system or video memory). |

Codes that come from Windows rather than the engine:

| Code | The cause |
| --- | --- |
| `0xC0000005`, `0xC0000374`, `0xC00000FD` | the engine stopped on a memory access error. |
| `0xC0000135`, `0xC0000142`, `0xC000007B` | a library (DLL) is missing or could not load. |
| `0xC000013A` | the session was closed from outside. |
| `0x887A0005`, `0x887A0006`, `0x887A0007`, `0x887A0020` | the graphics card stopped answering (driver reset or card lost). |

- After a freeze that the game's watchdog ended, the cause reads "the game froze, then stopped after 30 s.", whatever the code.
- On code 2 the title becomes **This PC cannot run the game**, with the engine's sentence and no **Relaunch**: relaunching changes nothing while the cause remains.
- When the unlock of multiple frame generation was turned off after the stop, the panel says so, with **Turn back on**.

What to do for each cause: [Troubleshooting](troubleshooting.md).

## The crash report

**Open the report** opens `crash-<date>.txt`. Its first lines:

```
cause: crash|device-removed|hang|out-of-memory|unsupported|other
code: 0x…
engine: kelvaroq <version> <commit>
console: series-x|series-s
time: <date and time, UTC>
summary: <one sentence>
```

- `summary` is the engine's sentence. When a mod acted on the game, it adds "A game mod was active: …". When other programs' DLLs were in the game (a trainer, an overlay, a mod or a script hook you chose), it adds "Third-party modules in the game: …": the stop may come from them.
- After an empty line, the detail: the graphics card and its driver, the thread that stopped, each third-party module and game mod, the exception, a short backtrace, and the last 200 log lines.
- Beside it, `crash-<date>.dmp`, a memory snapshot of at most 24 MB. There is none for a start-up error or a refused PC.

Mods that cause stops: [Mods](mods.md).

## Report an issue

**Report an issue** is the flag at the top of the launcher. It is also on a game's page, and **Export diagnostics** in Settings › Diagnostics opens the same window. After a stop, the "The game stopped" panel has the same parts. Nothing is sent: the report is a ZIP that stays on this PC until you share it yourself.

| Part | Content |
| --- | --- |
| **Engine log** | the current and previous session logs |
| **Last benchmark run** | the benchmark's and ScriptHook's logs, and the results |
| **Crash logs** | the crash reports found |
| **Shader preparation logs** | preparation results and the engine's messages |
| **Launcher log** | launcher starts, sessions and the engine profile used |
| **Performance monitor export** | the latest CSV saved from the monitor |
| **System summary** | GPU, driver, Windows, memory, the PC check, Kelvaroq's and the game's settings |

From the flag or a game's page, the engine log, the shader preparation logs, the launcher log and the system summary are ticked. After a stop, and in **Create a diagnostics report** (Settings › Diagnostics), every part found is ticked.

1. Tick what you saw (Black areas, Stutter, Flicker, Sound, Crash) and describe it under **Describe the problem (optional)**, or **What were you doing? (optional)** after a stop. Leave out anything personal.
2. Choose the parts.
3. **Save report…** writes one ZIP in a folder you choose; its `README.txt` lists what was left out. **Show in folder** then shows it, and **Logs folder** opens `%APPDATA%\Kelvaroq`.
4. To ask for help, attach the ZIP yourself to your message in the testers' space. Sharing it is your choice: it is a plain ZIP you can read first.

Reports that an earlier version kept for sending stay on this PC and are never sent.

### What is masked

Private paths, user and computer names and tokens are masked; of a long log, only its end is kept. E-mail addresses become `[e-mail]`; a link keeps only its site; IP addresses and identifiers are masked. Game files and saves are never included.

What still leaves the PC, and what happens to what earlier versions sent: Your data.
