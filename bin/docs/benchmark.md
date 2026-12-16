# Benchmark and results

Measure a game on this PC with the built-in benchmarking tool, then read and compare the results.

## The built-in benchmark

**Benchmark**, beside **Play** on a game's page, starts the game with the built-in benchmark for one launch. The last result shows under the button.

Made by enzo_frnt and its team (MIT license), adapted for Kelvaroq. A scripted camera flies six zones, at noon then at 22:00, the same on every PC: Island road, Downtown, Coast, Port road, House and Fast drive. At the end the game closes by itself and the results open in the launcher.

Before a first run:

- Prepare the game's shaders on the **Warm-up** page. A run measures the game, not the shader preparation; a partial preparation is enough.
- If you never went past the game's first screens, launch the game once and go past them.

## Start a run

| Setting | Choices | What it does |
| --- | --- | --- |
| **Save** | **Benchmark's save** (default), **My saves**, **Imported save** | the benchmark's save (the open world, past the prologue) is the same for everyone, so results compare. Each run starts from a copy: your saves are never changed |
| **Warm-up pass** | off by default | one unmeasured lap first: steadier results. Without it, as in the original benchmark, two runs can differ by up to 3 % |
| **Settings** | **Yours**, **Graphics card**, **Processor** | the game's settings during the run, below |
| **Runs** | 1, 2, 3, 4, 5, 10 | the route flown that many times in the same game; the result gives the mean and the spread |
| **Compare settings** | **Compare** | 2 to 4 configurations, each in a game of its own |
| **Pure measure (no performance panel)** | on or off | nothing is drawn over the measured pictures; the progress stays in the launcher |
| **Note** | free text | an overclock, an undervolt, what ran beside the game |

The card gives the run's duration, from this PC's earlier runs once there are some. It warns when other programs use more than 15 % of the processor: close them first. **Start the benchmark** launches the game.

**Import a benchmark save…** takes a save of your choice: pick the game's folder that holds `saves`. It serves the benchmark only, never your games; **Remove it** takes it away. When the benchmark's own save is missing from the installation, **Repair** puts it back.

## The three measures

| Settings | What the run uses |
| --- | --- |
| **Yours** | the game's settings as you set them |
| **Graphics card** | the same on every PC: native 4K, ray tracing where the card has it, no upscaler, no frame cap |
| **Processor** | the same on every PC: 1280×720, the upscaler in Performance (DLSS on an RTX card, FSR otherwise), ray tracing off, no frame cap |

**Graphics card** and **Processor** run in Series X, without frame generation, with Reflex off, from a copy of your settings: yours are back for the next game. Their results read "Standard benchmark: Graphics card" (or Processor) and never replace the result under the button.

## During the run

- The launcher shows the zone and the time left; so does the game, unless the measure is pure.
- Your mods and script hooks are set aside for the run and back for the next game. Programs that inject themselves on their own (a trainer, an overlay, a ScriptHook started apart) stay: close them before. See [Mods](mods.md).
- Do not open a menu or switch windows: a faded screen stops the run.
- **Benchmark: waiting to start. Move the camera (mouse or right stick).** The route has not started a minute after the game was ready: move the camera once.
- **The benchmark is waiting**: the game shows its first screens, asks a question, or the camera did not turn toward the road. Switch to the game and do it yourself: controller, keyboard and mouse work until the benchmark goes on. Esc stops it.
- **Stop the game** ends the run. In a series, finished runs are kept and the one in progress is dropped.

## Results

| Figure | Meaning |
| --- | --- |
| **Average FPS** | all the measured frames |
| **1% low** | the frame rate of the slowest 1 % of frames |
| Frames over 100 ms | the hitches you see, with the longest |
| **Average of the zones** | the mean of the zones' figures |
| p95, p99 | frame times, in ms |

FPS and frame times count the game's own frames only. With frame generation, the pictures shown a second come apart: "Pictures shown with frame generation". **Shaders: ready**, or how many the driver compiled during the run.

A table gives each zone: **Average FPS**, p95, p99, frames over 100 ms and its frame times. Under the figures:

- the change since the last comparable run (same settings, save, card and driver), "within the noise" when smaller than the spread of identical runs, or what differs from the previous run;
- in amber, a driver still busy or other programs over 15 % of the processor during the run: run it again.

Buttons: **Open the run folder**, **Copy the summary**, **Past runs**. Each run keeps its files in `%APPDATA%\Kelvaroq\benchmarks\<date>`.

### Series

With **Runs** above 1, the result is the mean of the complete runs ± standard deviation, followed by each run.

### Compare settings

1. Click **Compare** on the benchmark's card. The first column, **Current**, is your settings: the reference.
2. **Add** up to three configurations: upscaling and its mode, frame generation and its generator, ray tracing, **Output resolution**.
3. **Zones**: **2 zones**, enough to rank settings, or all of them.
4. **Start the comparison**. The launcher restarts the game for each configuration.
5. **Settings compared** ranks them on the frames the game renders; "≈" marks less than 2 %, within the noise. With frame generation, the pictures shown are beside them.
6. **Apply this one** writes a configuration to the game's settings. Until then, yours do not change.

## Captures

On the first measured pass of each zone, the engine takes a capture a quarter into the flight (noon) and three quarters into it (night): the same spot on every PC and in every version.

- The results show a row per zone, with the game's time under each capture. A click enlarges it; Esc closes it; **Open in the viewer** passes it to Windows.
- **Compare**, in the history, puts the captures of two runs side by side, zone by zone; an empty side reads "No capture".
- They stay in the run's folder (`shots\`), never go into a report, and are never cleaned up by the launcher.

## Environment

Read before and during the game, never asked; what cannot be read is left out.

| Line | Content |
| --- | --- |
| **GPU clocks at idle** | core and memory clocks just before the game |
| **GPU clocks under load** | over the measured flights: median, with the lowest and highest |
| **Power plan** | Balanced, High performance, Ultimate Performance, Power saver or Other; never the plan's name |
| **Processes at start** | how many processes ran when the run began |

The clocks are read on NVIDIA cards only, through the driver's own library, which changes nothing on the card.

## Note

Up to 500 characters on 4 lines, written on the start card, under the results, or later from the history. A series or a comparison has one note for all its runs. It stays on this PC.

## Past runs

**Past runs** lists each run of this PC: date, version, console, settings, result (**Complete**, **Interrupted**, **Crash**) and duration.

- **Hide interrupted** hides runs that did not finish.
- **Compare**: tick two complete runs. The comparison gives the change, the settings that differ and the captures side by side.
- **Trend** shows from two complete runs.
- **Export (CSV)** writes the whole history.

The **Community** view, statistics by card family, is no longer shown: the launcher sends no results.

## Your results stay on this PC

Nothing is sent, not even automatically: the results, the captures and the note stay in the run's folder and in **Past runs**. To share a result, use **Export (CSV)**, or **Report an issue**, whose **Last benchmark run** part holds the run's logs and results, and attach the file yourself to your message. See Your data.

## When a run stops

The results say what happened, where (before the open world, during the warm-up, or in a zone) and what to do; when the benchmark stops a run, it also gives its code, for a report. Zones measured before the stop are shown for information only.

| Message | What to do |
| --- | --- |
| The game froze for … s: the benchmark lost its route and stopped the run. | run it again: what was prepared is kept, and the next run usually goes through. If it stops in the same zone again, this PC is too slow there: lower the graphics settings |
| The game froze at a checkpoint: the benchmark refuses the run. | run it again |
| The benchmark stopped the run. | follow the line under it: change the save (the benchmark's own, or one on foot, outdoors, outside a mission), free disk space, or run it again; if it stops at the same place, save a report |
| The benchmark module could not set itself up. | reinstall Kelvaroq; if it happens again, save a report |
| Game frozen: no picture for 12 s. / Flight stuck. / Route stuck. | the game was stopped: run it again; if it stops at the same place, save a report |
| The game did not reach the open world in 15 minutes. | the same |
| The game never reached the open world: the benchmark needs a save past the prologue. | choose **Benchmark's save**, or a save past the prologue |
| Run stopped before the end. | run it again for a complete result |
| Run paused: the game was waiting for you. | play the game once normally past that point, then run the benchmark again |
| The run's pictures could not be read: no result. | run it again; if it happens again, save a report |
| The game's save failed: its error screen covers the picture. | a program is probably watching the folder (sync, antivirus): exclude `%APPDATA%\Kelvaroq\benchmarks`, then run it again |
| The game closed before the end. | run it again and leave the game open: it closes by itself at the end |
| The game stopped on an error. | save the error report that opens, then run it again |
| Failed: the benchmark's hook could not start. | close any program that injects itself into games (a trainer, an overlay, a ScriptHook started apart), then start the benchmark again. The details are in `shvi\shvi.log`, in the run folder |

For the report itself: [Logs and crash reports](crash-reports.md).
