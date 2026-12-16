# Écrire un script hook

Le point d'entrée qu'appelle Kelvaroq dans un script hook, ses règles, et comment tester un hook.

Un script hook est une DLL 64 bits que Kelvaroq charge après les mods et appelle une fois avec le jeu, avant son premier code. Les joueurs l'ajoutent sur la page Mods par **Ajouter un script hook…** ; voir [Mods](mods.fr.md).

## Le point d'entrée

Exportez une fonction C, `kelvaroq_on_title_mapped` :

```c
#include <stdint.h>
#include <wchar.h>

typedef struct KelvaroqTitleInfo {
    uint32_t struct_size;    /* 32 aujourd'hui ; ne lire que les champs connus */
    uint32_t version;        /* 1 */
    void *image_base;        /* où l'exécutable du jeu est projeté */
    uint64_t image_size;     /* sa taille en mémoire (SizeOfImage) */
    const wchar_t *exe_path; /* chemin complet de l'exécutable du jeu, UTF-16, valable toute la partie */
} KelvaroqTitleInfo;

__declspec(dllexport) int32_t kelvaroq_on_title_mapped(const KelvaroqTitleInfo *info);
```

| Champ | Valeur |
| --- | --- |
| `struct_size` | la taille de la structure transmise, 32 ou plus |
| `version` | 1 |
| `image_base`, `image_size` | où se trouve l'exécutable du jeu en mémoire, et sa taille |
| `exe_path` | l'exécutable du jeu, en UTF-16, valable jusqu'à la fin de la partie |

## Quand il est appelé

1. Kelvaroq projette le jeu et lie ses imports.
2. Kelvaroq pose ses propres crochets.
3. Les mods se chargent.
4. Chaque script hook se charge, dans l'ordre de la liste, et sa fonction `kelvaroq_on_title_mapped` est appelée aussitôt, sur le fil de démarrage du moteur.
5. Les DLL du jeu démarrent, puis ses rappels TLS et son point d'entrée.

## Règles

- Rendez 0. Toute autre valeur est notée `refused: mapped-title callback returned <n>` ; la DLL reste chargée.
- Sans l'export, le hook est noté `refused: missing mapped-title callback`. Son `DllMain` a déjà tourné à ce moment-là.
- Vérifiez `version` et `struct_size` avant de lire la structure.
- Rendez la main vite. Le jeu n'a pas encore démarré : ne l'attendez pas dans l'appel, lancez votre propre fil.
- Gardez `DllMain` court : le verrou du chargeur de Windows est pris.
- Compilez en x64. Une DLL 32 bits est refusée (`os error 193`).
- Le jeu est la version console. Des adresses prises dans une autre version ne s'appliquent pas : vérifiez la version visée, par exemple l'horodatage PE de son exécutable, et restez inerte sur toute autre.

Un mod ordinaire, du dossier des mods, ne reçoit aucun appel : seul son `DllMain` s'exécute, avant le premier code du jeu. Pour agir sur le jeu lui-même, écrivez un script hook.

## Tester un hook

1. Gardez le hook et ses fichiers dans un dossier à eux.
2. Sur la page Mods, choisissez un jeu, activez **Liste propre à ce jeu**, puis **Ajouter un script hook…** : le hook ne se charge qu'avec ce jeu.
3. Ouvrez la Fenêtre du journal (Paramètres › Diagnostic) et lancez le jeu. Le moteur écrit une ligne par hook :

```
host dll       "D:\\Mods\\mon-hook\\mon-hook.dll" loaded
host dll       "D:\\Mods\\autre\\autre.dll" refused: missing mapped-title callback
```

4. Après la partie, la page Mods indique **Chargé** ou **Refusé** avec la raison ; les mêmes lignes sont dans `%APPDATA%\Kelvaroq\session.log`.

Écrivez le journal de votre hook à côté de sa DLL : la page Mods y lit un journal de ScriptHook (`shvi.log`) pour signaler un conflit probable entre deux hooks. Pour un hook qui arrête le jeu, voir [Journaux et rapports de plantage](crash-reports.fr.md) : les rapports de plantage nomment chaque module tiers chargé dans le jeu.

## Sans le lanceur

Les scripts qui lancent eux-mêmes `native\kelvaroq-engine.exe` passent les listes dans deux variables. Le lanceur pose ou retire les deux à chaque lancement, d'après ses propres listes.

| Variable | Valeur |
| --- | --- |
| `KELVAROQ_LOAD_DLLS` | chemins complets des script hooks, séparés par `;`, dans l'ordre de chargement |
| `KELVAROQ_MODS` | noms de fichiers du dossier des mods, séparés par `;`, dans l'ordre de chargement (`all` : toutes ses DLL) |
