# Kelvaroq settings files

For players. French version: `settings.fr.md`.

## In short

- Each game keeps its settings in its own folder; the launcher's **Game settings** pages and the in-game menu (F10) read and write the same files, so a change made in one shows in the other.
- To compare two setups, or to move one to another PC, export a preset and import it there.
- Kelvaroq never changes the game's own files.

## Where the files are

| What | Where |
| --- | --- |
| A game's graphics, sound and language | `%APPDATA%\Kelvaroq\games\<key>\graphics.json` |
| A game's performance panel and key bindings | `%APPDATA%\Kelvaroq\games\<key>\overlay.toml` |
| Saved presets | `%APPDATA%\Kelvaroq\presets\<name>.json` |
| The launcher's own files, used as the starting point of a new game | `%APPDATA%\Kelvaroq\graphics.json`, `%APPDATA%\Kelvaroq\overlay.toml` |

`<key>` is a short code derived from the game's executable name; look for the folder changed last in `%APPDATA%\Kelvaroq\games`. Both files are plain text: you can open them in any editor, but close the game and the launcher's settings first, or your edit may be overwritten.

## One file for the launcher and F10

The launcher and the in-game menu write the same `graphics.json`. Each one rereads the file before it writes and changes only the keys you changed, so the two never undo each other. A setting marked **Next launch** below is saved at once and used the next time the game starts; during a game, the launcher shows it with a **Next launch** badge until then.

## Share or compare settings

1. Open the game's page, then **Game settings**.
2. Click **Presets**, then the export icon beside the preset (save the current settings first with **Save…** if needed).
3. Copy the `.json` file to the other PC. There, click **Presets**, then **Import…**.

A preset holds every setting of the game except the controls and the performance panel, and loading it keeps this PC's monitor, audio device, language and console. To compare 1:1 with another build, export the same preset from both and compare the two files in a text editor: each line is one key of the table below.

## Keys of `graphics.json`

Keys written `group.name` are inside the object `group` (`display`, `audio`). A key that is absent takes its default. **Remembered** means the launcher keeps the value for the upscaler it belongs to.

| Key | Values | Default | Applied |
| --- | --- | --- | --- |
| `language` | `system`, `en`, `fr`, `es`, `de`, `it`, `pt-BR`, `ru`, `pl`, `zh-CN` | `en` | Live |
| `upscaler` | `off`, `dlss`, `fsr`, `xess` | `auto` | Live |
| `dlss_mode` | `dlaa`, `quality`, `balanced`, `performance`, `ultra_performance`, `custom` | `performance` | Live |
| `render_scale` | 33 – 100 | `75` | Live |
| `sharpen` | 0 – 1 (step 0.1) | `0` | Live |
| `sharpen_dlss` | 0 – 1 (step 0.1) or `null` | — | Remembered |
| `sharpen_fsr` | 0 – 1 (step 0.1) or `null` | — | Remembered |
| `sharpen_xess` | 0 – 1 (step 0.1) or `null` | — | Remembered |
| `dlss_sharpener` | `nis`, `cas` | `nis` | Live |
| `frame_generation` | `off`, `2x`, `3x`, `4x`, `5x`, `6x`, `8x`, `dynamic` | `off` | Live |
| `frame_generation_multiplier` | `2`, `3`, `4`, `5`, `6`, `8` | `2` | Live |
| `frame_generation_auto` | `true`, `false` or `null` | `false` | Live |
| `frame_generator` | `dlss`, `fsr`, `xess` | `auto` | Live |
| `reflex` | `off`, `on`, `boost` | `on` | Live |
| `anti_lag` | `true`, `false` | `true` | Live |
| `vendor_latency` | `true`, `false` | `false` | Next launch |
| `frame_warp` | `true`, `false` | `false` | Live |
| `frame_warp_reach` | `10`, `15`, `19`, `25`, `30`, `40` | `19` | Live |
| `frame_warp_edges` | `mirror`, `stretch` | `mirror` | Live |
| `frame_rate_cap` | `0`, `20`, `30`, `40`, `60`, `120` | `0` | Live |
| `frame_rate_cap_frames` | `displayed`, `rendered` or `null` | `displayed` | Live |
| `texture_detail` | `0`, `1`, `2` | `0` | Live |
| `anisotropic_filtering` | `auto`, `2`, `4`, `8`, `16` | `auto` | Live |
| `draw_distance` | `50`, `60`, `70`, `80`, `90`, `100` or `null` | `100` | Live |
| `crowd_density` | `20`, `30`, `40`, `50`, `60`, `70`, `80`, `90`, `100` or `null` | `100` | Live |
| `traffic_density` | `20`, `30`, `40`, `50`, `60`, `70`, `80`, `90`, `100` or `null` | `100` | Live |
| `dlss_preset` | `default`, `recommended`, `j`, `k`, `l`, `m` | `default` | Next launch |
| `dlss_rr` | `true`, `false` or `null` | `false` | Live |
| `fsr_rr` | `true`, `false` or `null` | `false` | Live |
| `vram_limit_mb` | 2048 – 2147483647 | `0` (automatic) | Next launch |
| `texture_budget` | `game`, `reduced`, `auto` | `game` | Next launch |
| `alias_share` | `auto`, `on`, `off` | `auto` | Next launch |
| `console_request` | `series-x`, `series-s` or `null` | absent | Next launch |
| `ray_tracing_mode` | `dxr`, `off` or `null` | `dxr` | Next launch |
| `rt_off_light` | `uniform`, `off` | `uniform` | Next launch |
| `vignette` | `true`, `false` or `null` | `true` | Live |
| `depth_of_field` | `true`, `false` or `null` | `true` | Live |
| `heat_haze` | `true`, `false` or `null` | `true` | Live |
| `dark_edges` | `true`, `false` or `null` | `true` | Live |
| `aim_vignette` | `true`, `false` or `null` | `true` | Live |
| `speed_vignette` | `true`, `false` or `null` | `true` | Live |
| `mfg_unlocker` | `true`, `false` or `null` | `true` | Next launch |
| `dlss_fg_rtx2030` | `true`, `false` or `null` | `true` | Next launch |
| `xefg_mfg` | `true`, `false` or `null` | `true` | Next launch |
| `process_priority` | `normal`, `above_normal` | `normal` | Live |
| `cpu_placement` | `fast`, `title`, `free` | `fast` | Next launch |
| `efficient_cores` | `pipelines`, `all`, `off` | `pipelines` | Next launch |
| `pipeline_workers` | `0`, `1`, `2`, `4` | `0` | Next launch |
| `keep_awake` | `true`, `false` | `true` | Next launch |
| `display.mode` | `borderless`, `fullscreen`, `windowed` | `borderless` | Live |
| `display.aspect` | `wide`, `pillarbox`, `stretch`, `screen` | `screen` | Live |
| `display.shape` | `16:9`, `screen`, `21:9`, `32:9` | `16:9` | Next launch |
| `display.lines` | 720 – 2160 or `null` | absent | Next launch |
| `display.wide_ui` | `edges`, `centered` or `null` | absent | Next launch |
| `display.monitor` | text or `null` | absent | Next launch |
| `display.width` | 320 – 16384 or `null` | absent | Next launch |
| `display.height` | 320 – 16384 or `null` | absent | Next launch |
| `display.refresh` | 1 – 1000 or `null` | absent | Next launch |
| `display.tearing` | `true`, `false` | `true` | Next launch |
| `display.hdr` | `auto`, `on`, `off` | `off` | Next launch |
| `display.hdr_peak` | `0`, `400`, `600`, `800`, `1000`, `1500`, `2000`, `4000` | `0` | Next launch |
| `display.hdr_paper_white` | `80`, `100`, `150`, `200`, `250`, `300`, `400` | `200` | Next launch |
| `display.hdr_black` | `0`, `1`, `10`, `50`, `100`, `500`, `1000` | `0` | Next launch |
| `audio.device` | text or `null` | `default` | Live |
| `audio.device_name` | text or `null` | absent | Live |
| `audio.volume` | 0 – 100 or `null` | absent | Live |
| `audio.mute_unfocused` | `true`, `false` | `false` | Live |
| `audio.channels` | `auto`, `stereo`, `5.1`, `7.1` | `auto` | Live |
| `audio.latency` | `auto`, `low`, `safe` | `auto` | Live |
