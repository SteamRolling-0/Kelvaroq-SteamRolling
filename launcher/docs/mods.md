# Kelvaroq mods guide

For players, mod authors and their agents. Kelvaroq 0.3.1-test.31 and later. French version: `mods.fr.md`.

## In short

- **Mod**: a DLL copied into the mods folder and loaded before the game.
- **Script hook**: a DLL kept in its own folder that receives the game before its first code, such as an `.asi` loader.
- **`.asi` files** are scripts: Kelvaroq does not load them itself. Add their loader as a script hook and put the `.asi` files in that loader's folder.
- Nothing is on by default. Mods and script hooks run with full rights on your PC: only use those from authors you trust.
- Kelvaroq never changes the game's files. Do not put DLLs in the game's folder.

## 1. Installing a mod

### Folders

| What | Where |
| --- | --- |
| Mods | `%LOCALAPPDATA%\Kelvaroq\mods` |
| Removed mods | `%LOCALAPPDATA%\Kelvaroq\mods\removed` |
| Script hooks | where you keep them: any folder of this PC, by absolute path (not a network path) |
| Lists and order | `%APPDATA%\Kelvaroq\settings` (`mods`, `scriptHooks`; per game: `ownMods`, `mods`, `scriptHooks`) |
| Logs and crash reports | `%APPDATA%\Kelvaroq` |

### A mod

1. Open **Mods** in the left column (Ctrl+3).
2. Click **Add a mod…**, or drop the `.dll` files on the page. They are copied into the mods folder, turned off.
3. Turn the mod on. Mods that are on load in the order shown (01, 02…): drag a line or use the arrows to change it.
4. Start the game. After it, the line says **Loaded** or **Refused** with the reason.

You can also copy a `.dll` into the mods folder yourself (**Open mods folder**), then click **Refresh**.

### A script hook

1. Keep the hook with its own files in a folder of its own, for example `D:\Mods\my-hook\`. Leave it there: Kelvaroq uses it in place.
2. Click **Add a script hook…** and pick its `.dll`. Script hooks load after the mods, in the order shown.
3. Removing a script hook from the list only takes it off the list: its files stay where they are.

A script hook must export `kelvaroq_on_title_mapped` (section 3). A DLL without it is refused as a script hook: add it as a mod instead.

### `.asi` scripts

An `.asi` file is a DLL meant for an `.asi` loader. Kelvaroq has no `.asi` loader of its own:

1. Add the loader (for example a ScriptHook core, `shvi_core.dll`) as a script hook.
2. Put the `.asi` files where that loader reads them (for ScriptHook: its `plugins\` folder, beside it).
3. The loader writes its own log beside it (ScriptHook: `shvi.log`).

`.asi` files dropped on the Mods page are not added; the page says what loads them.

Loaders that pose as a Windows DLL in the game's folder (`dinput8.dll`, `version.dll`, `winmm.dll`…) are not used: Kelvaroq loads the game itself. Use a script hook.

### Load order

1. Kelvaroq sets its own hooks on the game.
2. Mods load, in the order of the list.
3. Script hooks load, in the order of the list; each one's `kelvaroq_on_title_mapped` is called as soon as it is loaded.
4. The game's DLLs start, then its first code runs.

A mod or script hook that fails is written in the log and left out; the game still starts.

### All games, or one game

- **All games (common list)** is used by every game without its own list.
- Choose a game at the top of the page, then turn on **This game's own list**: that game loads only its own list; the common list no longer applies to it. Its list starts as a copy of the common one.
- Changes apply at the next launch. The lists cannot be changed while a game is running.

### During a benchmark

The benchmark sets your mods and script hooks aside and loads only its own hook; your lists are back for the next game. A benchmark therefore never measures a mod. To see what a mod costs, play the same place with and without it, with the performance panel (F9).

## 2. The Mods page

- **List selector** at the top: the common list or one game's list, with what it means for the games below it.
- **Mods guide** (top right): this file.
- **Warning**, once: mods and script hooks have full rights on your PC.
- **Mods to load**: each line gives the load order, the name (the DLL's description, else its file name), the version, the file, its size and date, the arrows, **Remove** and the switch. A mod that is on but no longer in the folder says so.
- **Script hooks**: the same, by absolute path.
- **Removed**: mods taken off go to `mods\removed`, never deleted without asking. **Put back** returns one; **Delete…** asks again before erasing it. Adding a file whose name is already there asks first, and the earlier file goes to the removed ones.
- **Tags from the last game**, read in `session.log`:
  - **Loaded**: the engine loaded it.
  - **Refused**: with the engine's reason (section 4).
  - **Likely conflict**: two or more script hooks were loaded, and the `shvi.log` beside one of them, written during that game, says it did not take hold of the game.
- **Built-in benchmark**: the benchmark's own hook. It loads only for a benchmark started from a game's page.

## 3. Script hooks: `kelvaroq_on_title_mapped`

Kelvaroq calls one function in each script hook, once:

```c
#include <stdint.h>
#include <wchar.h>

typedef struct KelvaroqTitleInfo {
    uint32_t struct_size;    /* 32 today; read only what you know */
    uint32_t version;        /* 1 */
    void *image_base;        /* where the game's executable is mapped */
    uint64_t image_size;     /* its size in memory (SizeOfImage) */
    const wchar_t *exe_path; /* absolute path of the game's executable, UTF-16, valid for the whole game */
} KelvaroqTitleInfo;

__declspec(dllexport) int32_t kelvaroq_on_title_mapped(const KelvaroqTitleInfo *info);
```

- When: on the engine's start-up thread, after the game is mapped and its imports bound, after Kelvaroq's own hooks and the mods, before the game's DLLs start, its TLS callbacks and its entry point.
- Return 0. Any other value is logged as `refused: mapped-title callback returned <n>`; the DLL stays loaded.
- Without the export, the hook is logged as `refused: missing mapped-title callback`. Its `DllMain` has already run by then.
- Check `version` (1) and `struct_size` (32 or more) before reading.
- Return quickly. Do not wait for the game in the callback: the game has not started yet. Start your own thread to wait for it.
- Keep `DllMain` short (the Windows loader lock is held).
- Build for x64. A 32-bit DLL is refused (`os error 193`).
- The game is the console build. Addresses taken from another version do not apply: check the build you target (for example its executable's PE timestamp) and stay inert on any other.

A mod (a DLL of the mods folder) gets no call from Kelvaroq: only its `DllMain` runs, before the game's first code. To work on the game, write a script hook.

For scripts and agents that start `native\kelvaroq-engine.exe` themselves, the launcher passes the lists in two variables (it sets or clears them at every launch, from its lists):

| Variable | Value |
| --- | --- |
| `KELVAROQ_MODS` | file names of the mods folder separated by `;`, in load order (`all`: every DLL there, by name) |
| `KELVAROQ_LOAD_DLLS` | absolute paths of the script hooks separated by `;`, in load order |

`kelvaroq-cli launch` uses the launcher's lists, like the Play button.

## 4. Logs, and a mod that crashes

### Where to look

| What | Where |
| --- | --- |
| The last game's engine log | `%APPDATA%\Kelvaroq\session.log` (the game before: `session-previous.log`). Kept while Settings › Diagnostics › **Session log** is on (the default). |
| Live, during a game | Settings › Diagnostics › **Journal window**: mods and script hooks are among the lines it shows by default. |
| Crash reports | `%APPDATA%\Kelvaroq\crash-<date>-<time>.txt`, with a `.dmp` beside it (the 20 latest are kept). |
| A ScriptHook's own log | `shvi.log`, beside its `.dll` |
| The launcher's log | `%APPDATA%\Kelvaroq\launcher.log` |

### The lines in `session.log`

One line per mod and per script hook, loaded or refused (the engine writes paths with doubled backslashes):

```
mod            "C:\\…\\Kelvaroq\\mods\\free-camera.dll" loaded
mod            "loose-files.dll" refused: file missing from mods folder
host dll       "D:\\Mods\\my-hook\\shvi_core.dll" loaded
host dll       "D:\\Tools\\trainer.dll" refused: missing mapped-title callback
```

| Reason | Meaning | What to do |
| --- | --- | --- |
| `file missing from mods folder` | the mod is on, but its file left the folder | put it back, or turn it off |
| `expected a .dll file name` | not a DLL name | only `.dll` files are mods |
| `missing mapped-title callback` | a DLL without `kelvaroq_on_title_mapped`, given as a script hook | add it as a mod, or ask its author for a Kelvaroq script hook |
| `mapped-title callback returned <n>` | the script hook refused the game (often: another build of the game) | read the hook's own log |
| `… (os error 126)` | the DLL, or one it needs, was not found (a missing runtime, a file that should be beside it) | install what it needs; keep a hook's files beside it |
| `… (os error 193)` | not an x64 DLL | use its 64-bit build |
| `… (os error 1114)` | its `DllMain` failed | ask its author |

The text before `(os error <n>)` is Windows' own message, in Windows' language: go by the number.

### When the game stops

1. **The game stopped** panel: the cause and a summary. "The game froze, then stopped after 30 s" means the game stopped answering and its own watchdog ended it after 30 s. A mod or a script that waits on the game is a usual suspect. Up to test.29, this case was shown as an access violation.
2. **The crash report** (`crash-<date>-<time>.txt`). Its first lines:

   ```
   cause: crash|device-removed|hang|out-of-memory|unsupported|other
   code: 0x…
   engine: kelvaroq <version> <commit>
   console: series-x|series-s
   time: <UTC>
   summary: <one sentence>[ Third-party modules in the game: <names>.]
   ```

   The detail lists `third-party modules (<n>, a fault may be theirs): …`: every module that is not Windows', the graphics driver's, Kelvaroq's or the game's own. Your mods, script hooks and their `.asi` are there, and so are injectors and overlays started on their own (marked `(overlay)`). `(mapped as the title's, not in the game's package)` marks a DLL added to the game's folder, or one of the game's replaced. A frame of your DLL in the backtrace is a strong sign.
3. **Narrow it down.** Turn off every mod and script hook (or give the game its own empty list), play the same place again, then turn them back on half at a time.
4. **ScriptHook-type hooks**: read their `shvi.log`. `required signatures missing for title build …; staying inert`: built for another version of the game. `tick hook failed; staying inert`: another hook took hold of the game first.
5. **Report it.** The flag at the top of the launcher (**Report an issue**) saves a ZIP of the logs and crash reports on this PC. Say which mods and versions were on. If it only happens with one mod, tell its author first.

Engine exit codes: 0 normal, 1 start-up error, 2 this PC or Windows refused, 3 crash, 4 graphics card lost, 5 hang, 6 out of memory.

## 5. Mods known to cause problems

- **Two ScriptHook-type script hooks in one game.** Only the first one takes hold of the game. The second one's `shvi.log` says `0 raw hits`, `tick needs the script_call detour…` and `tick hook failed; staying inert`, and the Mods page tags it **Likely conflict**. Keep one.
- **Trainers, injectors and overlays started on their own**, outside the Mods page. They enter the game without Kelvaroq knowing, stay during a benchmark (close them first), and show up in crash reports as third-party modules. NVIDIA's capture module (`nvspcap64.dll`) is in many reports: the NVIDIA app loads it even with its overlay off, and it is not a cause by itself.
- **ReShade and its add-ons** (`.addon`, `.addon64`). The Mods page does not load ReShade, and ReShade in the engine's process (DLSS, frame generation, the F10 menu) is untested and unsupported.
- **sov87's weather fix.** It corrects the game's own logic (weather, seasons): it is a game mod, not an emulation defect, since the game behaves the same way on console, and Kelvaroq does not build it in. It needs ReShade, which the Mods page does not load: ReShade add-ons are not supported, whereas a mod DLL or a script hook loads before the game's first code.
- **Mods made for another version of the game** (another platform or another build): their addresses do not match. A careful one stays inert and says so in its log; others crash.
- **DLLs in the game's folder**: proxy loaders (`dinput8.dll`, `version.dll`…) are not used, and a DLL added there or replacing one of the game's is named in crash reports. Keep the game's folder as installed.
- **32-bit DLLs**: refused (`os error 193`).

## 6. Quick reference for agents

- Mods folder: `%LOCALAPPDATA%\Kelvaroq\mods`; removed: `mods\removed`; settings: `%APPDATA%\Kelvaroq\settings` (JSON: `mods` = file names, `scriptHooks` = absolute paths, at most 16; `library[].ownMods`, `library[].mods`, `library[].scriptHooks`).
- Engine variables: `KELVAROQ_MODS` (`;`-separated file names, or `all`), `KELVAROQ_LOAD_DLLS` (`;`-separated absolute paths). The launcher sets or clears both at every launch, from the game's list or the common one; a benchmark run clears `KELVAROQ_MODS` and sets `KELVAROQ_LOAD_DLLS` to its own hook only.
- Script hook export: `int32_t kelvaroq_on_title_mapped(const KelvaroqTitleInfo *)`, C ABI, x64, return 0; struct `{u32 struct_size = 32; u32 version = 1; void *image_base; u64 image_size; const wchar_t *exe_path}`.
- Load order: Kelvaroq's hooks → `KELVAROQ_MODS` in order → `KELVAROQ_LOAD_DLLS` in order (load, then callback) → the game's DLLs, TLS callbacks, entry point.
- Log lines (`%APPDATA%\Kelvaroq\session.log`): `^\s*(mod|host dll)\s+"(.+)"\s+(loaded|refused: <reason>)$`; also `mods           no DLLs found` (with `all`).
- Crash report: `%APPDATA%\Kelvaroq\crash-YYYYMMDD-HHMMSS.txt` (+ `.dmp`); header keys `cause`, `code`, `engine`, `console`, `time`, `summary`; detail line `third-party modules (<n>, a fault may be theirs): <names>` or `third-party modules: none`.
- Exit codes: 0 normal, 1 start-up, 2 refused PC, 3 crash, 4 card lost, 5 hang, 6 out of memory.
