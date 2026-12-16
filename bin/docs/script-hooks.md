# Writing a script hook

The entry point Kelvaroq calls in a script hook, its rules, and how to test a hook.

A script hook is a 64-bit DLL that Kelvaroq loads after the mods and calls once with the game, before the game's first code. Players add it on the Mods page with **Add a script hook…**; see [Mods](mods.md).

## The entry point

Export one C function, `kelvaroq_on_title_mapped`:

```c
#include <stdint.h>
#include <wchar.h>

typedef struct KelvaroqTitleInfo {
    uint32_t struct_size;    /* 32 today; read only the fields you know */
    uint32_t version;        /* 1 */
    void *image_base;        /* where the game's executable is mapped */
    uint64_t image_size;     /* its size in memory (SizeOfImage) */
    const wchar_t *exe_path; /* full path of the game's executable, UTF-16, valid for the whole game */
} KelvaroqTitleInfo;

__declspec(dllexport) int32_t kelvaroq_on_title_mapped(const KelvaroqTitleInfo *info);
```

| Field | Value |
| --- | --- |
| `struct_size` | the size of the structure Kelvaroq passes, 32 or more |
| `version` | 1 |
| `image_base`, `image_size` | where the game's executable lies in memory, and its size |
| `exe_path` | the game's executable, UTF-16, kept valid until the game ends |

## When it is called

1. Kelvaroq maps the game and binds its imports.
2. Kelvaroq sets its own hooks.
3. The mods load.
4. Each script hook loads, in the order of the list, and its `kelvaroq_on_title_mapped` is called at once, on the engine's start-up thread.
5. The game's own DLLs start, then its TLS callbacks and its entry point run.

## Rules

- Return 0. Any other value is logged as `refused: mapped-title callback returned <n>`; the DLL stays loaded.
- Without the export, the hook is logged as `refused: missing mapped-title callback`. Its `DllMain` has already run by then.
- Check `version` and `struct_size` before reading the structure.
- Return quickly. The game has not started yet: do not wait for it in the call, start a thread of your own.
- Keep `DllMain` short: the Windows loader lock is held.
- Build for x64. A 32-bit DLL is refused (`os error 193`).
- The game is the console build. Addresses taken from another version do not apply: check the build you target, for example its executable's PE timestamp, and stay inert on any other.

A plain mod, from the mods folder, gets no call: only its `DllMain` runs, before the game's first code. To work on the game itself, write a script hook.

## Test a hook

1. Keep the hook and its files in a folder of their own.
2. On the Mods page, pick one game, turn on **This game's own list**, then **Add a script hook…**: the hook loads only with that game.
3. Open the Journal window (Settings › Diagnostics) and start the game. The engine writes one line per hook:

```
host dll       "D:\\Mods\\my-hook\\my-hook.dll" loaded
host dll       "D:\\Mods\\other\\other.dll" refused: missing mapped-title callback
```

4. After the game, the Mods page shows **Loaded** or **Refused** with the reason; the same lines are in `%APPDATA%\Kelvaroq\session.log`.

Write your hook's own log beside its DLL: the Mods page reads a ScriptHook log (`shvi.log`) there to tell a likely conflict between two hooks. For a hook that stops the game, see [Logs and crash reports](crash-reports.md): crash reports name every third-party module loaded in the game.

## Without the launcher

Scripts that start `native\kelvaroq-engine.exe` themselves pass the lists in two variables. The launcher sets or clears both at every launch, from its own lists.

| Variable | Value |
| --- | --- |
| `KELVAROQ_LOAD_DLLS` | full paths of the script hooks, separated by `;`, in load order |
| `KELVAROQ_MODS` | file names from the mods folder, separated by `;`, in load order (`all`: every DLL there) |
