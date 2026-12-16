# Recommended settings

See what the launcher recommends for your PC, how it picks it, and apply it to a game.

## What the launcher picks

From the graphics card, its video memory and the PC's memory, the launcher picks one set of settings for this PC. Nothing is picked while the card or the memory is unknown.

- **First start.** At the second step, once the hardware is known, the launcher applies them: the console of new games, the two memory budgets and the image. A console you pick on that step stays yours.
- **A game added later** starts with this PC's recommended image.
- **In the game**, **Recommended settings** in the in-game menu (F10) applies the same image. See [In-game menu](f10-menu.md).
- **On a game's page**, **Game settings** shows what differs from it, setting by setting.

## On a game's page

Under **Game settings**:

- At the top, **Matches the recommendation**, or **3 differences from the recommendation** with **Restore**.
- In the column of categories, an amber number counts the differences of **Picture**, **Upscaling & frame generation** and **Ray tracing**.
- A setting that differs has an amber dot and, under it, **Recommended:** with the value and **Apply**, for that setting alone. The reason, when it helps, shows under the pointer. The notice that follows can undo it.
- **Presets** › **Recommended settings** applies the recommended image at once, without a preview. It is ticked while the game uses it.

The two memory budgets are the launcher's, for every game: they are counted at the top, and set in Settings › General › **Console and memory**.

## Optimize for this PC

**Restore** opens **Optimize for this PC**, a preview: nothing changes before you apply.

1. Each line is a setting that would change: its value now → the recommended value, with a short reason when it helps (**16 GB card**, **NVIDIA card**). The lines go by effect: upscaler, upscaler mode, ray tracing, frame generation, textures, frame rate, then console, Reflex, memory budgets and display.
2. Every line is ticked. Untick what you want to keep: **Apply all** becomes **Apply selection**.
3. **Already right:** lists the settings already at their recommended value.
4. After you apply, a notice says how many settings changed. Its **Undo** puts the earlier values back.

A new console makes that game's shaders to prepare again: each console has its own cache.

On the game's **Overview**, a strip says **Your settings are heavier than recommended for this GPU** when:

- the game runs without upscaling at an output of 1440 lines or more where an upscaler is recommended (**No upscaling at 3840 × 2160.**), unless your last game's base frame rate already reaches the target below;
- or your last game ran under 30 fps with a setting heavier than recommended (**Last session: 24 fps.**).

Its **Optimize…** opens the same preview. The cross closes the strip until the launcher restarts.

## Settings covered

| Setting | Recommended |
| --- | --- |
| **Console** | Series X with 12 GB of video memory and 16 GB of memory or more; Series S otherwise |
| **Upscaler** | DLSS on an NVIDIA RTX card, FSR on other cards |
| **Upscaler mode** | from the base frame rate, below |
| **Frame generation** | Off, except ×2 for a base of 40 to 45 fps on Series X, below |
| **Ray tracing** | On with a card that has DXR 1.1, off without |
| **Texture detail** | **Full** from 8 GB of video memory, **2 levels down** under 8 GB |
| **Frame rate** | 60 fps on the high and medium tiers, 30 fps on the entry tier and below |
| **NVIDIA Reflex** | On with an NVIDIA card |
| **Streaming budget** | by tier, below |
| **Graphics card budget** | **Whole card** |
| **Display** | **Borderless fullscreen** on the main monitor at its native size, with the wider view on a monitor wider than 16:9 |

The recommended image also has an output resolution: the largest size tested on that console that fits the main monitor, 2560 × 1440 at most on Series S. The first start, **Presets** › **Recommended settings** and F10 apply it; **Optimize for this PC** does not list it.

## Tiers

Settings › Hardware shows the tier as **Performance tier**; a PC below the entry tier shows there as entry.

| Tier | Video memory and memory | Console | Frame rate | Streaming budget |
| --- | --- | --- | --- | --- |
| High | 16 GB and 32 GB or more | Series X | 60 fps | **Game's own** |
| Medium | 12 GB and 16 GB or more | Series X | 60 fps | 5,000 MB; **Game's own** from 16 GB of video memory |
| Entry | 8 GB and 16 GB or more | Series S | 30 fps | **Game's own** |
| Below entry | less | Series S | 30 fps | 3,500 MB |

Without Resizable BAR, the streaming budget and the texture detail go by the next lower band of video memory: 16 GB counts as 12, 12 as 10, 10 as 8, 8 as less than 8. A 12 GB card without it gets 4,000 MB on Series X.

A streaming budget you pick in Settings › General stays yours. One set by the recommendation follows it at each start.

## Upscaler mode and frame generation

The base is the frame rate without frame generation. The launcher picks the sharpest upscaler mode whose base holds the target.

1. **Target.** 45 fps on Series X, where the game runs at 60. 30 fps on Series S, where it runs at 30; a base of 28.5 counts as holding it.
2. **Modes.** From the sharpest: DLAA (native with FSR), Quality, Balanced, Performance. Only the modes that render 720 lines or more: at 1080p, DLAA or Quality. Never Ultra performance.
3. **Choice.** The sharpest mode whose base reaches the target. A sharper mode also stays when its base is 30 fps or more and the lightest mode would gain less than 10 %. Otherwise, the lightest mode allowed.
4. **Frame generation.** ×2 only when the chosen mode's base is between 40 and 45 fps, on a card that makes ×2. Otherwise off, and never on Series S. The video memory alone never turns it on.

Where the base comes from:

- **After a game on this card**: the base measured in your last game, over 2 minutes or more of play in the world with the same settings (menus and loading screens left out), on the recommended console, and with ray tracing on when it is recommended. The other modes are worked out from that measure.
- **Before that**: an estimate for the card's family, from benchmark results. A card outside the list goes by its tier.

Either way, the base is never counted above the game's own frame rate. After each game, the measure can change the recommended mode, and the number of differences follows.

When frame generation is on and the base is too low (your last game under 30 fps without generation; with no measure yet, a card of 8 GB or less), the game's page says so under it, in a **Base too low** line. See Upscaling and frame generation.
