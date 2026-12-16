# NVIDIA profile and Repair

Know what the NVIDIA driver profile sets for the engine, how it is kept in place, and what Repair fixes.

## The profile

On an NVIDIA card, the launcher gives the engine a profile of its own in the NVIDIA driver settings, named **Kelvaroq**. It is the card **Recommended NVIDIA profile** in Settings › Hardware. The tool that writes it, `kelvaroq-nvprofile.exe`, is next to the launcher.

The profile holds `kelvaroq-engine.exe` and the executables of the games in your library, and only the settings measured for the engine:

| Setting | Value | Why |
| --- | --- | --- |
| Shader heap address space | 1 GiB, instead of the driver's DirectX 12 default of 512 MiB | more room for the shaders, ray tracing ones included |
| Driver shader cache size | 10 GB | the driver opens its whole shader cache at every start; a smaller cache keeps that memory low, and the engine's own pipelines leave the driver little to compile |

Changing driver settings needs administrator rights: Windows may ask once. NVIDIA's own profiles are never changed.

| Control | What it does | Default |
| --- | --- | --- |
| **Keep the profile up to date** | On: the profile is applied, and checked before each game. Off: it is removed from the driver, whose own settings apply. | On |
| **Apply now** | Applies the profile at once. | — |
| **Remove the profile** | Deletes the Kelvaroq profile from the driver, and nothing else. | — |
| **Repair** | See [Repair](#repair) below. Greyed during a game. | — |

The line under the switch gives the state:

- **Applied: the engine and your games use it from their next launch.**
- **Applied before the next game starts.**
- **Missing or changed in the driver.**
- **Windows did not give administrator rights: the profile is not applied. Apply it from here when you want.**
- **Off: the driver's own settings are used.**
- **The engine is in the NVIDIA profile "…": Kelvaroq's settings do not apply to it.**

## Before each game

The driver can lose the profile without the launcher seeing it: a clean driver install, NVIDIA's settings reset or imported. So, while **Keep the profile up to date** is on, the launcher reads the driver before each game (read only) and checks three things: the profile is there, the engine is in it, each setting has its value.

- Something missing or changed, or the library's games changed since the last time: the profile is applied again before the game.
- Administrator rights refused before: the launcher does not ask again, and says it in one line: **Kelvaroq's NVIDIA profile is missing or changed: Settings › Hardware › Repair.**
- No NVIDIA driver answers: nothing is checked.

The game starts in every case. What the check found goes to `launcher.log`, and crash reports carry the profile's state.

## The engine in another profile

Another tool can put `kelvaroq-engine.exe` in a profile of its own. Kelvaroq's settings then do not reach the engine. Before a game, once per launcher start, the launcher asks **Take the engine back?**: *It is in the NVIDIA profile "…", where Kelvaroq's settings do not apply.*

- **Take back** moves the engine into the Kelvaroq profile, then the game starts.
- **Leave it** changes nothing, and the game starts.

The engine is never moved without your yes. Crash reports never carry the other profile's name.

## Repair

Settings › Hardware, in the NVIDIA profile card. **Repair** runs these steps, then sums up what it did:

1. **The profile** is applied again, while **Keep the profile up to date** is on. Off, it is left as it is.
2. **The driver's caches** of the engine that are too large for this PC, or outdated (made for an earlier engine), are set aside: renamed `.old`, not deleted. The driver makes new ones.
3. **Old installations**: the launcher looks in `%LOCALAPPDATA%`, `%APPDATA%` and `%LOCALAPPDATA%\Programs` for what earlier installations left: an engine's folder, its cache, its data folder. They are recognized by what they hold, never by a name. When it finds some, it asks **Remove old installations?**: *Folders: 2 (3.1 GiB). Saves stay where they are.* **Remove** or **Keep**.
4. **The engine in another profile**: **Take the engine back?**, as above.

The summary is one notice: **NVIDIA profile applied again.** or **NVIDIA profile already in place.**, then **Driver caches set aside: 1.**, **Old installations removed: 2 (3.1 GiB).**, **Saves left in place.**, or **Nothing to repair.**

> Repair never touches a save. Every `saves` and `storage` folder, and every copy of the saves made before a folder move, stays where it is, with the folders that hold it.

Never taken for an old installation: Kelvaroq's current folders, the folders set in Settings › Storage, the launcher's folder, the games' folders and Windows' temporary folder. Nothing is removed while an engine runs (**Old installations not removed: an engine is running.**). Each folder is checked again just before its removal, and a file in use stays (**Partly removed, files in use: 1.**).

## The driver's shader cache file

The NVIDIA driver keeps the engine's compiled shaders in one file of `%LOCALAPPDATA%\NVIDIA\DXCache` and maps it whole at every start. The profile's 10 GB size does not shrink a file already there. After each game or shader preparation, while no engine runs, the launcher sets the engine's file aside when it is over this PC's threshold, or when the engine's shader cache changed with a new version.

| PC memory | Threshold |
| --- | --- |
| 16 GB or less, or unknown | 8 GB |
| up to 32 GB | 16 GB |
| more than 32 GB | 32 GB |

A file set aside is deleted 7 days later, at a start of the launcher. Only the engine's own files are touched, by their exact names.

Settings › Storage › Shaders and cache › **Game's driver cache** › **Clear…** sets it aside at once: *The graphics driver makes a new one at the next start. The old file is kept (.old).*

## Without an NVIDIA card

On an AMD or Intel card there is no profile, no **Recommended NVIDIA profile** card, no **Repair** button and no **Game's driver cache** row. The driver's own settings apply.
