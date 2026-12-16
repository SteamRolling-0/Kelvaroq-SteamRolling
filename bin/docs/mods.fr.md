# Guide des mods de Kelvaroq

Pour les joueurs, les auteurs de mods et leurs agents. Kelvaroq 0.3.1-test.31 et suivants. Version anglaise : `mods.md`.

## En bref

- **Mod** : une DLL copiée dans le dossier des mods et chargée avant le jeu.
- **Script hook** : une DLL gardée dans son propre dossier, qui reçoit le jeu avant son premier code, comme un chargeur d'`.asi`.
- **Les fichiers `.asi`** sont des scripts : Kelvaroq ne les charge pas lui-même. Ajoutez leur chargeur comme script hook et mettez les `.asi` dans le dossier de ce chargeur.
- Rien n'est activé par défaut. Les mods et les script hooks s'exécutent avec tous les droits sur votre PC : n'utilisez que ceux d'auteurs de confiance.
- Kelvaroq ne modifie jamais les fichiers du jeu. Ne mettez pas de DLL dans le dossier du jeu.

## 1. Installer un mod

### Dossiers

| Quoi | Où |
| --- | --- |
| Mods | `%LOCALAPPDATA%\Kelvaroq\mods` |
| Mods retirés | `%LOCALAPPDATA%\Kelvaroq\mods\removed` |
| Script hooks | là où vous les gardez : n'importe quel dossier de ce PC, par chemin absolu (pas un chemin réseau) |
| Listes et ordre | `%APPDATA%\Kelvaroq\settings` (`mods`, `scriptHooks` ; par jeu : `ownMods`, `mods`, `scriptHooks`) |
| Journaux et rapports de plantage | `%APPDATA%\Kelvaroq` |

### Un mod

1. Ouvrez **Mods** dans la colonne de gauche (Ctrl+3).
2. Cliquez sur **Ajouter un mod…**, ou déposez les fichiers `.dll` sur la page. Ils sont copiés dans le dossier des mods, désactivés.
3. Activez le mod. Les mods actifs se chargent dans l'ordre affiché (01, 02…) : glissez une ligne ou utilisez les flèches pour le changer.
4. Lancez le jeu. Après la partie, la ligne indique **Chargé** ou **Refusé** avec la raison.

Vous pouvez aussi copier vous-même une `.dll` dans le dossier des mods (**Ouvrir le dossier des mods**), puis cliquer sur **Actualiser**.

### Un script hook

1. Gardez le hook et ses fichiers dans un dossier à lui, par exemple `D:\Mods\mon-hook\`. Laissez-le là : Kelvaroq l'utilise sur place.
2. Cliquez sur **Ajouter un script hook…** et choisissez sa `.dll`. Les script hooks se chargent après les mods, dans l'ordre affiché.
3. Retirer un script hook de la liste ne fait que l'ôter de la liste : ses fichiers restent où ils sont.

Un script hook doit exporter `kelvaroq_on_title_mapped` (section 3). Une DLL sans cette fonction est refusée comme script hook : ajoutez-la plutôt comme mod.

### Les scripts `.asi`

Un fichier `.asi` est une DLL destinée à un chargeur d'`.asi`. Kelvaroq n'a pas de chargeur d'`.asi` à lui :

1. Ajoutez le chargeur (par exemple un cœur ScriptHook, `shvi_core.dll`) comme script hook.
2. Mettez les `.asi` là où ce chargeur les lit (pour ScriptHook : son dossier `plugins\`, à côté de lui).
3. Le chargeur écrit son propre journal à côté de lui (ScriptHook : `shvi.log`).

Des `.asi` déposés sur la page Mods ne sont pas ajoutés ; la page dit ce qui les charge.

Les chargeurs qui se font passer pour une DLL de Windows dans le dossier du jeu (`dinput8.dll`, `version.dll`, `winmm.dll`…) ne servent pas : Kelvaroq charge le jeu lui-même. Utilisez un script hook.

### Ordre de chargement

1. Kelvaroq pose ses propres crochets sur le jeu.
2. Les mods se chargent, dans l'ordre de la liste.
3. Les script hooks se chargent, dans l'ordre de la liste ; la fonction `kelvaroq_on_title_mapped` de chacun est appelée dès qu'il est chargé.
4. Les DLL du jeu démarrent, puis son premier code s'exécute.

Un mod ou un script hook qui échoue est noté dans le journal et laissé de côté ; le jeu démarre quand même.

### Tous les jeux, ou un seul

- **Tous les jeux (liste commune)** sert à tout jeu qui n'a pas sa propre liste.
- Choisissez un jeu en haut de la page, puis activez **Liste propre à ce jeu** : ce jeu ne charge que sa propre liste ; la liste commune ne s'applique plus à lui. Sa liste part d'une copie de la liste commune.
- Les changements valent au lancement suivant. Les listes ne se modifient pas pendant une partie.

### Pendant un benchmark

Le benchmark met vos mods et script hooks de côté et ne charge que son propre hook ; vos listes reviennent à la partie suivante. Un benchmark ne mesure donc jamais un mod. Pour voir ce que coûte un mod, jouez au même endroit avec et sans lui, avec le panneau de performances (F9).

## 2. La page Mods

- **Le choix de la liste**, en haut : la liste commune ou celle d'un jeu, avec ce qu'elle signifie pour les jeux, juste en dessous.
- **Guide des mods** (en haut à droite) : ce fichier.
- **L'avertissement**, une seule fois : les mods et les script hooks ont tous les droits sur votre PC.
- **Mods à charger** : chaque ligne donne le rang de chargement, le nom (la description de la DLL, sinon son nom de fichier), la version, le fichier, sa taille et sa date, les flèches, **Retirer** et l'interrupteur. Un mod activé mais absent du dossier le dit.
- **Script hooks** : de même, par chemin absolu.
- **Retirés** : les mods retirés vont dans `mods\removed` et ne sont jamais effacés sans question. **Remettre** en rend un ; **Supprimer…** redemande avant de l'effacer. Ajouter un fichier dont le nom existe déjà pose d'abord une question, et l'ancien fichier rejoint les retirés.
- **Les étiquettes de la dernière partie**, lues dans `session.log` :
  - **Chargé** : le moteur l'a chargé.
  - **Refusé** : avec la raison du moteur (section 4).
  - **Conflit probable** : au moins deux script hooks étaient chargés, et le `shvi.log` à côté de l'un d'eux, écrit pendant cette partie, dit qu'il n'a pas pris la main sur le jeu.
- **Benchmark intégré** : le hook du benchmark. Il ne se charge que pour un benchmark lancé depuis la page d'un jeu.

## 3. Script hooks : `kelvaroq_on_title_mapped`

Kelvaroq appelle une fonction de chaque script hook, une fois :

```c
#include <stdint.h>
#include <wchar.h>

typedef struct KelvaroqTitleInfo {
    uint32_t struct_size;    /* 32 aujourd'hui ; ne lire que ce que l'on connaît */
    uint32_t version;        /* 1 */
    void *image_base;        /* où l'exécutable du jeu est projeté */
    uint64_t image_size;     /* sa taille en mémoire (SizeOfImage) */
    const wchar_t *exe_path; /* chemin absolu de l'exécutable du jeu, UTF-16, valable toute la partie */
} KelvaroqTitleInfo;

__declspec(dllexport) int32_t kelvaroq_on_title_mapped(const KelvaroqTitleInfo *info);
```

- Quand : sur le fil de démarrage du moteur, une fois le jeu projeté et ses imports liés, après les crochets de Kelvaroq et les mods, avant le démarrage des DLL du jeu, ses rappels TLS et son point d'entrée.
- Rendez 0. Toute autre valeur est notée `refused: mapped-title callback returned <n>` ; la DLL reste chargée.
- Sans l'export, le hook est noté `refused: missing mapped-title callback`. Son `DllMain` a déjà tourné à ce moment-là.
- Vérifiez `version` (1) et `struct_size` (32 ou plus) avant de lire.
- Rendez la main vite. N'attendez pas le jeu dans l'appel : il n'a pas encore démarré. Lancez votre propre fil pour l'attendre.
- Gardez `DllMain` court (le verrou du chargeur de Windows est pris).
- Compilez en x64. Une DLL 32 bits est refusée (`os error 193`).
- Le jeu est la version console. Des adresses prises dans une autre version ne s'appliquent pas : vérifiez la version que vous visez (par exemple l'horodatage PE de son exécutable) et restez inerte sur toute autre.

Un mod (une DLL du dossier des mods) ne reçoit aucun appel de Kelvaroq : seul son `DllMain` s'exécute, avant le premier code du jeu. Pour agir sur le jeu, écrivez un script hook.

Pour les scripts et les agents qui lancent eux-mêmes `native\kelvaroq-engine.exe`, le lanceur passe les listes dans deux variables (il les pose ou les retire à chaque lancement, d'après ses listes) :

| Variable | Valeur |
| --- | --- |
| `KELVAROQ_MODS` | noms de fichiers du dossier des mods séparés par `;`, dans l'ordre de chargement (`all` : toutes ses DLL, par nom) |
| `KELVAROQ_LOAD_DLLS` | chemins absolus des script hooks séparés par `;`, dans l'ordre de chargement |

`kelvaroq-cli launch` prend les listes du lanceur, comme le bouton Jouer.

## 4. Journaux, et un mod qui plante

### Où regarder

| Quoi | Où |
| --- | --- |
| Le journal du moteur de la dernière partie | `%APPDATA%\Kelvaroq\session.log` (la partie d'avant : `session-previous.log`). Gardé tant que Paramètres › Diagnostic › **Journal de session** est activé (par défaut). |
| En direct, pendant une partie | Paramètres › Diagnostic › **Fenêtre du journal** : les mods et script hooks font partie des lignes affichées par défaut. |
| Rapports de plantage | `%APPDATA%\Kelvaroq\crash-<date>-<heure>.txt`, avec un `.dmp` à côté (les 20 plus récents sont gardés). |
| Le journal propre d'un ScriptHook | `shvi.log`, à côté de sa `.dll` |
| Le journal du lanceur | `%APPDATA%\Kelvaroq\launcher.log` |

### Les lignes de `session.log`

Une ligne par mod et par script hook, chargé ou refusé (le moteur écrit les chemins avec des barres obliques inverses doublées) :

```
mod            "C:\\…\\Kelvaroq\\mods\\free-camera.dll" loaded
mod            "loose-files.dll" refused: file missing from mods folder
host dll       "D:\\Mods\\mon-hook\\shvi_core.dll" loaded
host dll       "D:\\Outils\\trainer.dll" refused: missing mapped-title callback
```

| Raison | Sens | Que faire |
| --- | --- | --- |
| `file missing from mods folder` | le mod est activé, mais son fichier a quitté le dossier | le remettre, ou le désactiver |
| `expected a .dll file name` | pas un nom de DLL | seuls les fichiers `.dll` sont des mods |
| `missing mapped-title callback` | une DLL sans `kelvaroq_on_title_mapped`, donnée comme script hook | l'ajouter comme mod, ou demander à son auteur un script hook pour Kelvaroq |
| `mapped-title callback returned <n>` | le script hook a refusé le jeu (souvent : une autre version du jeu) | lire le journal propre du hook |
| `… (os error 126)` | la DLL, ou une DLL dont elle a besoin, est introuvable (un runtime manquant, un fichier qui devrait être à côté) | installer ce qu'il lui faut ; garder les fichiers d'un hook à côté de lui |
| `… (os error 193)` | pas une DLL x64 | prendre sa version 64 bits |
| `… (os error 1114)` | son `DllMain` a échoué | demander à son auteur |

Le texte avant `(os error <n>)` est le message de Windows, dans la langue de Windows : fiez-vous au numéro.

### Quand le jeu s'arrête

1. **Le panneau « Le jeu s'est arrêté »** : la cause et un résumé. « Le jeu s'est figé, puis s'est arrêté au bout de 30 s » signifie que le jeu ne répondait plus et que son propre chien de garde l'a arrêté au bout de 30 s. Un mod ou un script qui attend le jeu est un suspect habituel. Jusqu'à test.29, ce cas était présenté comme une violation d'accès.
2. **Le rapport de plantage** (`crash-<date>-<heure>.txt`). Ses premières lignes :

   ```
   cause: crash|device-removed|hang|out-of-memory|unsupported|other
   code: 0x…
   engine: kelvaroq <version> <commit>
   console: series-x|series-s
   time: <UTC>
   summary: <une phrase>[ Third-party modules in the game: <noms>.]
   ```

   Le détail liste `third-party modules (<n>, a fault may be theirs): …` : chaque module qui n'est ni de Windows, ni du pilote graphique, ni de Kelvaroq, ni du jeu. Vos mods, vos script hooks et leurs `.asi` y figurent, comme les injecteurs et les overlays lancés à part (marqués `(overlay)`). `(mapped as the title's, not in the game's package)` désigne une DLL ajoutée au dossier du jeu, ou une DLL du jeu remplacée. Un cadre de votre DLL dans la trace d'appels est un signe fort.
3. **Isolez.** Désactivez tous les mods et script hooks (ou donnez au jeu une liste propre vide), rejouez au même endroit, puis réactivez-les par moitié.
4. **Hooks de type ScriptHook** : lisez leur `shvi.log`. `required signatures missing for title build …; staying inert` : fait pour une autre version du jeu. `tick hook failed; staying inert` : un autre hook a pris la main sur le jeu avant lui.
5. **Signalez-le.** Le drapeau en haut du lanceur (**Signaler un problème**) enregistre sur ce PC un ZIP des journaux et des rapports de plantage. Dites quels mods étaient activés, et leurs versions. Si cela n'arrive qu'avec un mod, prévenez d'abord son auteur.

Codes de sortie du moteur : 0 normal, 1 erreur de démarrage, 2 PC ou Windows refusé, 3 plantage, 4 carte graphique perdue, 5 blocage, 6 mémoire épuisée.

## 5. Mods connus pour poser problème

- **Deux script hooks de type ScriptHook dans la même partie.** Seul le premier prend la main sur le jeu. Le `shvi.log` du second dit `0 raw hits`, `tick needs the script_call detour…` et `tick hook failed; staying inert`, et la page Mods l'étiquette **Conflit probable**. Gardez-en un seul.
- **Trainers, injecteurs et overlays lancés à part**, hors de la page Mods. Ils entrent dans le jeu sans que Kelvaroq le sache, restent pendant un benchmark (fermez-les avant) et apparaissent dans les rapports de plantage comme modules tiers. Le module de capture de NVIDIA (`nvspcap64.dll`) figure dans beaucoup de rapports : l'application NVIDIA le charge même overlay coupé, et il n'est pas une cause à lui seul.
- **ReShade et ses add-ons** (`.addon`, `.addon64`). La page Mods ne charge pas ReShade, et ReShade dans le processus du moteur (DLSS, génération d'images, menu F10) n'est ni testé ni pris en charge.
- **Le correctif météo de sov87.** Il corrige la logique du jeu lui-même (météo, saisons) : c'est un mod de jeu, pas un défaut d'émulation, car le jeu se comporte de la même façon sur console, et Kelvaroq ne l'intègre pas. Il demande ReShade, que la page Mods ne charge pas : les add-ons ReShade ne sont pas pris en charge, alors qu'une DLL de mod ou un script hook se charge avant le premier code du jeu.
- **Les mods faits pour une autre version du jeu** (une autre plateforme ou une autre version) : leurs adresses ne correspondent pas. Un mod soigné reste inerte et le dit dans son journal ; les autres plantent.
- **Des DLL dans le dossier du jeu** : les chargeurs par substitution (`dinput8.dll`, `version.dll`…) ne servent pas, et une DLL ajoutée là ou qui remplace une DLL du jeu est nommée dans les rapports de plantage. Gardez le dossier du jeu tel qu'il a été installé.
- **Les DLL 32 bits** : refusées (`os error 193`).

## 6. Aide-mémoire pour les agents

- Dossier des mods : `%LOCALAPPDATA%\Kelvaroq\mods` ; retirés : `mods\removed` ; réglages : `%APPDATA%\Kelvaroq\settings` (JSON : `mods` = noms de fichiers, `scriptHooks` = chemins absolus, 16 au plus ; `library[].ownMods`, `library[].mods`, `library[].scriptHooks`).
- Variables du moteur : `KELVAROQ_MODS` (noms de fichiers séparés par `;`, ou `all`), `KELVAROQ_LOAD_DLLS` (chemins absolus séparés par `;`). Le lanceur pose ou retire les deux à chaque lancement, d'après la liste du jeu ou la liste commune ; un benchmark retire `KELVAROQ_MODS` et ne met que son propre hook dans `KELVAROQ_LOAD_DLLS`.
- Export d'un script hook : `int32_t kelvaroq_on_title_mapped(const KelvaroqTitleInfo *)`, ABI C, x64, rend 0 ; structure `{u32 struct_size = 32; u32 version = 1; void *image_base; u64 image_size; const wchar_t *exe_path}`.
- Ordre : crochets de Kelvaroq → `KELVAROQ_MODS` dans l'ordre → `KELVAROQ_LOAD_DLLS` dans l'ordre (chargement, puis appel) → DLL du jeu, rappels TLS, point d'entrée.
- Lignes du journal (`%APPDATA%\Kelvaroq\session.log`) : `^\s*(mod|host dll)\s+"(.+)"\s+(loaded|refused: <raison>)$` ; aussi `mods           no DLLs found` (avec `all`).
- Rapport de plantage : `%APPDATA%\Kelvaroq\crash-AAAAMMJJ-HHMMSS.txt` (+ `.dmp`) ; clés d'en-tête `cause`, `code`, `engine`, `console`, `time`, `summary` ; ligne de détail `third-party modules (<n>, a fault may be theirs): <noms>` ou `third-party modules: none`.
- Codes de sortie : 0 normal, 1 démarrage, 2 PC refusé, 3 plantage, 4 carte perdue, 5 blocage, 6 mémoire épuisée.
