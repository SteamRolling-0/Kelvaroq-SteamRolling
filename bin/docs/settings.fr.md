# Fichiers de réglages de Kelvaroq

Pour les joueurs. Version anglaise : `settings.md`.

## En bref

- Chaque jeu garde ses réglages dans son propre dossier ; les pages **Paramètres du jeu** du lanceur et le menu en jeu (F10) lisent et écrivent les mêmes fichiers : un changement fait de l'un apparaît dans l'autre.
- Pour comparer deux configurations, ou en porter une sur un autre PC, exportez un préréglage et importez-le là-bas.
- Kelvaroq ne modifie jamais les fichiers du jeu.

## Où sont les fichiers

| Quoi | Où |
| --- | --- |
| Image, son et langue d'un jeu | `%APPDATA%\Kelvaroq\games\<clé>\graphics.json` |
| Panneau de performances et touches d'un jeu | `%APPDATA%\Kelvaroq\games\<clé>\overlay.toml` |
| Préréglages enregistrés | `%APPDATA%\Kelvaroq\presets\<nom>.json` |
| Fichiers du lanceur, point de départ d'un nouveau jeu | `%APPDATA%\Kelvaroq\graphics.json`, `%APPDATA%\Kelvaroq\overlay.toml` |

`<clé>` est un court code tiré du nom de l'exécutable du jeu ; cherchez le dossier modifié en dernier dans `%APPDATA%\Kelvaroq\games`. Les deux fichiers sont du texte : n'importe quel éditeur les ouvre, mais fermez d'abord le jeu et les réglages du lanceur, sinon votre modification peut être écrasée.

## Un seul fichier pour le lanceur et F10

Le lanceur et le menu en jeu écrivent le même `graphics.json`. Chacun relit le fichier avant d'écrire et ne change que les clés que vous avez changées : ils ne s'annulent jamais l'un l'autre. Un réglage marqué **Prochain lancement** ci-dessous est enregistré tout de suite et pris au prochain démarrage du jeu ; pendant une partie, le lanceur l'affiche avec l'étiquette **Prochain lancement** jusque-là.

## Partager ou comparer des réglages

1. Ouvrez la page du jeu, puis **Paramètres du jeu**.
2. Cliquez sur **Préréglages**, puis sur l'icône d'export à côté du préréglage (enregistrez d'abord les réglages actuels avec **Enregistrer…** si besoin).
3. Copiez le fichier `.json` sur l'autre PC. Là, cliquez sur **Préréglages**, puis **Importer…**.

Un préréglage contient tous les réglages du jeu, sauf les commandes et le panneau de performances, et son chargement garde l'écran, le périphérique audio, la langue et la console de ce PC. Pour comparer 1:1 avec un autre build, exportez le même préréglage des deux côtés et comparez les deux fichiers dans un éditeur de texte : chaque ligne est une clé du tableau ci-dessous.

## Clés de `graphics.json`

Les clés écrites `groupe.nom` sont dans l'objet `groupe` (`display`, `audio`). Une clé absente prend son défaut. **Mémorisé** veut dire que le lanceur garde la valeur pour le générateur d'image (mise à l'échelle) auquel elle appartient.

| Clé | Valeurs | Défaut | Prise en compte |
| --- | --- | --- | --- |
| `language` | `system`, `en`, `fr`, `es`, `de`, `it`, `pt-BR`, `ru`, `pl`, `zh-CN` | `en` | En direct |
| `upscaler` | `off`, `dlss`, `fsr`, `xess` | `auto` | En direct |
| `dlss_mode` | `dlaa`, `quality`, `balanced`, `performance`, `ultra_performance`, `custom` | `performance` | En direct |
| `render_scale` | 33 – 100 | `75` | En direct |
| `sharpen` | 0 – 1 (pas 0.1) | `0` | En direct |
| `sharpen_dlss` | 0 – 1 (pas 0.1) ou `null` | — | Mémorisé |
| `sharpen_fsr` | 0 – 1 (pas 0.1) ou `null` | — | Mémorisé |
| `sharpen_xess` | 0 – 1 (pas 0.1) ou `null` | — | Mémorisé |
| `dlss_sharpener` | `nis`, `cas` | `nis` | En direct |
| `frame_generation` | `off`, `2x`, `3x`, `4x`, `5x`, `6x`, `8x`, `dynamic` | `off` | En direct |
| `frame_generation_multiplier` | `2`, `3`, `4`, `5`, `6`, `8` | `2` | En direct |
| `frame_generation_auto` | `true`, `false` ou `null` | `false` | En direct |
| `frame_generator` | `dlss`, `fsr`, `xess` | `auto` | En direct |
| `reflex` | `off`, `on`, `boost` | `on` | En direct |
| `anti_lag` | `true`, `false` | `true` | En direct |
| `vendor_latency` | `true`, `false` | `false` | Prochain lancement |
| `frame_warp` | `true`, `false` | `false` | En direct |
| `frame_warp_reach` | `10`, `15`, `19`, `25`, `30`, `40` | `19` | En direct |
| `frame_warp_edges` | `mirror`, `stretch` | `mirror` | En direct |
| `frame_rate_cap` | `0`, `20`, `30`, `40`, `60`, `120` | `0` | En direct |
| `frame_rate_cap_frames` | `displayed`, `rendered` ou `null` | `displayed` | En direct |
| `texture_detail` | `0`, `1`, `2` | `0` | En direct |
| `anisotropic_filtering` | `auto`, `2`, `4`, `8`, `16` | `auto` | En direct |
| `draw_distance` | `50`, `60`, `70`, `80`, `90`, `100` ou `null` | `100` | En direct |
| `crowd_density` | `20`, `30`, `40`, `50`, `60`, `70`, `80`, `90`, `100` ou `null` | `100` | En direct |
| `traffic_density` | `20`, `30`, `40`, `50`, `60`, `70`, `80`, `90`, `100` ou `null` | `100` | En direct |
| `dlss_preset` | `default`, `recommended`, `j`, `k`, `l`, `m` | `default` | Prochain lancement |
| `dlss_rr` | `true`, `false` ou `null` | `false` | En direct |
| `fsr_rr` | `true`, `false` ou `null` | `false` | En direct |
| `vram_limit_mb` | 2048 – 2147483647 | `0` (automatique) | Prochain lancement |
| `texture_budget` | `game`, `reduced`, `auto` | `game` | Prochain lancement |
| `alias_share` | `auto`, `on`, `off` | `auto` | Prochain lancement |
| `console_request` | `series-x`, `series-s` ou `null` | absent | Prochain lancement |
| `ray_tracing_mode` | `dxr`, `off` ou `null` | `dxr` | Prochain lancement |
| `rt_off_light` | `uniform`, `off` | `uniform` | Prochain lancement |
| `vignette` | `true`, `false` ou `null` | `true` | En direct |
| `depth_of_field` | `true`, `false` ou `null` | `true` | En direct |
| `heat_haze` | `true`, `false` ou `null` | `true` | En direct |
| `dark_edges` | `true`, `false` ou `null` | `true` | En direct |
| `aim_vignette` | `true`, `false` ou `null` | `true` | En direct |
| `speed_vignette` | `true`, `false` ou `null` | `true` | En direct |
| `mfg_unlocker` | `true`, `false` ou `null` | `true` | Prochain lancement |
| `dlss_fg_rtx2030` | `true`, `false` ou `null` | `true` | Prochain lancement |
| `xefg_mfg` | `true`, `false` ou `null` | `true` | Prochain lancement |
| `process_priority` | `normal`, `above_normal` | `normal` | En direct |
| `cpu_placement` | `fast`, `title`, `free` | `fast` | Prochain lancement |
| `efficient_cores` | `pipelines`, `all`, `off` | `pipelines` | Prochain lancement |
| `pipeline_workers` | `0`, `1`, `2`, `4` | `0` | Prochain lancement |
| `keep_awake` | `true`, `false` | `true` | Prochain lancement |
| `display.mode` | `borderless`, `fullscreen`, `windowed` | `borderless` | En direct |
| `display.aspect` | `wide`, `pillarbox`, `stretch`, `screen` | `screen` | En direct |
| `display.shape` | `16:9`, `screen`, `21:9`, `32:9` | `16:9` | Prochain lancement |
| `display.lines` | 720 – 2160 ou `null` | absent | Prochain lancement |
| `display.wide_ui` | `edges`, `centered` ou `null` | absent | Prochain lancement |
| `display.monitor` | texte ou `null` | absent | Prochain lancement |
| `display.width` | 320 – 16384 ou `null` | absent | Prochain lancement |
| `display.height` | 320 – 16384 ou `null` | absent | Prochain lancement |
| `display.refresh` | 1 – 1000 ou `null` | absent | Prochain lancement |
| `display.tearing` | `true`, `false` | `true` | Prochain lancement |
| `display.hdr` | `auto`, `on`, `off` | `off` | Prochain lancement |
| `display.hdr_peak` | `0`, `400`, `600`, `800`, `1000`, `1500`, `2000`, `4000` | `0` | Prochain lancement |
| `display.hdr_paper_white` | `80`, `100`, `150`, `200`, `250`, `300`, `400` | `200` | Prochain lancement |
| `display.hdr_black` | `0`, `1`, `10`, `50`, `100`, `500`, `1000` | `0` | Prochain lancement |
| `audio.device` | texte ou `null` | `default` | En direct |
| `audio.device_name` | texte ou `null` | absent | En direct |
| `audio.volume` | 0 – 100 ou `null` | absent | En direct |
| `audio.mute_unfocused` | `true`, `false` | `false` | En direct |
| `audio.channels` | `auto`, `stereo`, `5.1`, `7.1` | `auto` | En direct |
| `audio.latency` | `auto`, `low`, `safe` | `auto` | En direct |
