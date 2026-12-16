# In-game menu (F10)

Open the in-game menu from the keyboard or a controller, move through it, and find every setting of each page.

## The menu’s pages

- [Picture](f10-picture.md): The display, the output, the console, the resolution, the frame rate, the textures and the video memory.
- [Upscaling & frame generation](f10-upscaling.md): The upscaler and its mode, sharpening, frame generation, Reflex and the DLSS model.
- [Ray tracing](f10-raytracing.md): Ray tracing's settings: reflections, structures, shadows and lights.
- [Game quality](f10-quality.md): The game's own picture settings, those whose effect on PC is not verified, and the add-ons.
- [Performance panel](f10-panel.md): What the performance panel shows over the game, and its keys.
- [Controls & keys](f10-controls.md): The keyboard, the mouse and the controller: keys, camera, vibrations and the menu's buttons.
- [Sound](f10-sound.md): The output device, the volume, the speakers and the latency.
- [Language](#language): The language of the game and of the launcher.
- [About](#about): The credits, and where the license texts are.

## Open and close the menu

| From | Opens and closes the menu |
| --- | --- |
| Keyboard | **F10** |
| Controller | hold the PS button 0.5 s, or View + Menu together 1 s (set by **Open this menu with a controller**, on **Controls & keys**) |

- While the menu is open, the game receives no keys and no buttons.
- The controller's gesture never reaches the game: View or Menu pressed alone reaches it 80 ms later.
- **F9** shows the performance panel. F11 and Alt+Enter switch the window.
- The game's page in the launcher, **Game settings**, has the same pages and writes the same files: a change made on one side shows on the other.

## Move in the menu

The menu opens on the list of pages, at the left.

| Action | Keyboard | Controller |
| --- | --- | --- |
| Move | arrows | d-pad or left stick |
| Open a page, select | Enter or Space | A (Cross) |
| Change a value | ← → | ← → |
| Back to the list of pages | Esc or Backspace | B (Circle) |
| Previous or next page | Page Up, Page Down, Tab, Shift+Tab, Q, E | LB, RB (L1, R1) |
| First or last row | Home, End | |
| Back to **Default** | Delete | Y |
| Search every page | Ctrl+F or / | View (Create) |
| Close | F10, or Esc on the list of pages | Menu (Options) |

The mouse works too: click a row or a value, scroll with the wheel.

## When a change applies

Each row says when it applies:

- **Live**: at once.
- **Live, at the next renderer reset**: after a short pause, while the picture is rebuilt. These rows, and frame generation, wait until you stop changing them: they apply 1.5 s after the last change, or at once with **Apply**.
- **Next launch**: at the next start of the game. A row changed during the game shows **NEXT LAUNCH**. **Restart the game** (on **Game quality**, and on any page with a change waiting), pressed twice within 5 s, restarts the game now; unsaved progress is lost.

A locked row says why, for example “Set by … for this session; your choice is kept.” when the launcher's command or a variable fixes it. Rows not available in this version are folded at the bottom of their page, under **Not available in this version**.

Most rows offer **Default** first. For the game's own settings, it is the game's value, as on the console; for Kelvaroq's settings, it is the value in the Default column below. At the first launch, the launcher writes the [recommended settings](recommendations.md) for this PC.

## Quit the game

**Quit game** sits on the list of pages, after the last page and before the first.

1. Open the menu: it starts on the list of pages.
2. Go to **Quit game**: B on the controller, or ↑ from the first page (↓ from the last) on the keyboard.
3. Confirm with A or Enter: the menu asks **Quit?**, with **No** selected.
4. Choose **Yes** with →, then confirm. The game closes as with the window's close button.

On a controller: B, A, →, A.

## Language

**Windows language**, English, Français, Español, Deutsch, Italiano, Português (Brasil), Русский. The choice applies at once and also changes the launcher's language.

## About

The credits, and where the license texts of third-party components are: the `licenses` folder of the installation.
