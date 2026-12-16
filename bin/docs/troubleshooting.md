# Troubleshooting

The game stops, freezes, shows orange dots or runs short of memory: what it means and what to do.

Each section starts from what you see. To save what happened in a report you can share: [Logs and crash reports](crash-reports.md).

## The game stops with code 4

**The graphics card was removed by the driver.** The driver took the card away from the game, after a reset or a fault of the card; the game cannot go on. With one of Windows' own codes instead of code 4, the panel says **the graphics card stopped answering (driver reset or card lost).**

1. Relaunch. The session after a lost card records detailed graphics card diagnostics by itself, once; its report then says what the card was doing.
2. If it stops again, save the report from the panel: see [Report an issue](crash-reports.md#report-an-issue). Its system summary carries the Windows events around the loss.
3. If the PC check says the driver is old, update it. On an NVIDIA card, **Repair** also helps: see [Graphics driver](#graphics-driver).

**Detailed graphics card diagnostics** (Settings › Diagnostics, off by default) records them in every session. It is slower: turn it on only when asked to.

## "The game froze, then stopped after 30 s"

The picture froze, and the game's own watchdog ended it 30 seconds later. The crash report names an access violation at that moment: that is how the watchdog stops the game, not what froze it.

- During a benchmark, the panel adds **The freeze happened while the benchmark moved between two zones.** Run the benchmark again: what was prepared is kept, and the next run usually goes through.
- In a game, relaunch, then save the report with what you were doing.

## Orange dots at night

Bright orange dots appear around lights at night. One known cause is **Shared surface memory** (F10 › Picture), which saves video memory by letting render surfaces share it.

| Card | **Auto** | What to do |
| --- | --- | --- |
| 8 to 10 GB | shares: the card's budget is under 10 GB | if dots appear: F10 › Picture › Shared surface memory › **Off** |
| 12 GB or more | does not share | leave **Auto** |

- The setting applies at the next start of the game.
- **Off** uses more video memory: watch the VRAM row of the performance panel (F9).
- The launcher has the same row: game page › **Game settings** › **Picture** › **Advanced**, under Memory.
- Forced to **On** with a card of 10 GB or more, the launcher warns in amber: "With 10 GB or more, “On” can leave orange dots at night: Auto is enough."
- If dots remain with **Off**, report it with the place and the time of day.

## The graphics card fills up

Late textures, stutter and frames over 100 ms, with the VRAM row of F9 close to the card's size. Most often on 8 GB cards.

- Under 12 GB of video memory, the launcher recommends the Series S profile. On an 8 GB card it holds full texture detail: 5.6 to 6.2 GB measured, 6.5 GB at its peak. See Series X and S.
- **Texture detail** (F10 › Picture): one or two levels down free video memory at once.
- **Streaming budget** (Settings › General › Console and memory): lower it if the card fills up; it applies at the next launch. In Series S it never goes under 3,500 MB.
- **Graphics card budget**, in the same card: lower it for a card shared with other programs.
- Without Resizable BAR, the launcher's recommendation sets the streaming budget and texture detail one notch lower: turn it on in the BIOS (the PC check says how).
- Leave **Shared surface memory** on **Auto** unless orange dots appear.

The values the launcher picks for each card: [Recommended settings](recommendations.md).

## PCs with 16 GB of memory

The PC check (Settings › Hardware) has two rows for them.

- **System memory**: under 16 GiB, "Low system memory. 16 GiB of RAM is recommended for loading."
- **Virtual memory**: "Up to … (RAM and page file); a game needs about …". A game asks about 26 GB plus the card's memory (16 GB at most), and at least the RAM plus the card's memory plus 8 GB. With 16 GB of RAM and an 8 GB card: about 34 GB, so a page file of at least 18,432 MB.

Below what a game asks, Windows can refuse memory and the game stops, often while loading (exit code 6). The row then says what to change in your case: no page file, a fixed size too small, a drive too full for it to grow, or Windows' own cap. The way there: Start › type "View advanced system settings" › Performance: Settings › Advanced › Virtual memory: Change. Windows accepts the page file on any drive.

Before **Play**, the same check asks "Windows may run out of memory", with **Play anyway**. Once you play anyway, it does not ask again while the launcher stays open.

## Graphics driver

- **Graphics driver**, in the PC check, gives the version and its date. An NVIDIA driver shows as NVIDIA publishes it (621.14, not Windows' 32.0.16.2114). A driver more than a year old gets "This driver dates from …": install the latest one from the card's maker.
- After a driver update, the launcher says **Graphics driver updated**: "Shaders prepared for the previous driver no longer apply." Run the Warm-up again.
- On an NVIDIA card, Kelvaroq's profile is checked before each game and applied again if it is missing or changed. If the engine sits in another NVIDIA profile, the launcher asks **Take the engine back?**
- **Repair** (Settings › Hardware › Recommended NVIDIA profile) applies the profile again, sets aside driver caches that are too large or outdated, and offers to remove what old installations left behind. Saves are never touched.
- **Game's driver cache** › **Clear…** (Settings › Storage › Shaders and cache, NVIDIA cards) sets aside the game's driver cache; the driver makes a new one at the next start, and the old file is kept (`.old`).

More on the profile: [NVIDIA profile](nvidia-profile.md).

## "This PC cannot run the game"

The engine checked the PC before starting the game and stopped (exit code 2). The panel gives its sentence, and no **Relaunch**: relaunching changes nothing while the cause remains.

| Cause | What to do |
| --- | --- |
| Windows older than build 19044 | **Play** and the Warm-up do not start the engine: "Windows 10 21H2 (build 19044) or later required". Install the latest feature update with Windows Update: Windows 10 21H2/22H2, LTSC 2021, or Windows 11 |
| "Unsupported GPU. Missing …" | the card lacks Direct3D 12 with Shader Model 6.6, mesh shaders or Resource Binding Tier 3: an NVIDIA RTX 20, AMD Radeon RX 6000, Intel Arc or newer is needed. Update the graphics driver, then look at Settings › Hardware again |

## The Warm-up stops

- "Reading the game's shaders stopped (code …)."
- "The engine stopped twice while preparing (… of … made)."

Start the Warm-up again: finished work is kept. If it happens again, check that your antivirus did not block `kelvaroq-engine.exe` (Windows Security › Protection history). Allow it, restore it if it was quarantined, then start again.

An antivirus can also remove a file of the engine. The launcher then names what is missing before the game starts ("The engine is missing. Extract the complete package into one folder.", or the replacement shaders, or the DirectX 12 runtime): allow Kelvaroq in the antivirus, then reinstall it.

## The launcher window turns black or grey

After a game whose video memory overflowed, or a driver reset, the launcher's window can stop drawing. It reopens by itself on the same page: at once if nothing runs, otherwise when the game, the benchmark, the Warm-up or the task in progress ends.

- While it waits: "The window can no longer draw: the graphics driver was reset. It reopens by itself once the work in progress ends."
- Then: "The window was reopened: the graphics driver had been reset."
- After a second loss in a row, the window draws with the processor.

If the game itself also stopped, see [The graphics card fills up](#the-graphics-card-fills-up).
