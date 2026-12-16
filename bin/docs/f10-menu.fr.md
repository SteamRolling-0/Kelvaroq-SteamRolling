# Menu en jeu (F10)

Ouvrir le menu en jeu au clavier ou à la manette, s'y déplacer, et trouver chaque réglage de chaque page.

## Les pages du menu

- [Image](f10-picture.fr.md) : L'affichage, la sortie, la console, la résolution, la cadence, les textures et la mémoire vidéo.
- [Mise à l'échelle et génération d'images](f10-upscaling.fr.md) : La mise à l'échelle et son mode, la netteté, la génération d'images, Reflex et le modèle DLSS.
- [Lancer de rayons](f10-raytracing.fr.md) : Les réglages du lancer de rayons : reflets, structures, ombres et lumières.
- [Qualité du jeu](f10-quality.fr.md) : Les réglages d'image du jeu lui-même, ceux dont l'effet sur PC n'est pas vérifié, et les extensions.
- [Panneau de performances](f10-panel.fr.md) : Ce que le panneau de performances montre par-dessus le jeu, et ses touches.
- [Commandes et touches](f10-controls.fr.md) : Le clavier, la souris et la manette : touches, caméra, vibrations et boutons du menu.
- [Son](f10-sound.fr.md) : La sortie, le volume, les haut-parleurs et la latence.
- [Langue](#langue) : La langue du jeu et du lanceur.
- [À propos](#à-propos) : Les crédits, et où sont les textes des licences.

## Ouvrir et fermer le menu

| Depuis | Ouvre et ferme le menu |
| --- | --- |
| Clavier | **F10** |
| Manette | tenir la touche PS 0,5 s, ou View + Menu ensemble 1 s (réglé par **Ouvrir ce menu à la manette**, page **Commandes et touches**) |

- Tant que le menu est ouvert, le jeu ne reçoit ni touche ni bouton.
- Le geste de la manette n'arrive jamais au jeu : View ou Menu pressé seul lui arrive 80 ms plus tard.
- **F9** affiche le panneau de performances. F11 et Alt+Entrée basculent la fenêtre.
- La page du jeu dans le lanceur, **Paramètres du jeu**, a les mêmes pages et écrit les mêmes fichiers : un changement fait d'un côté apparaît de l'autre.

## Se déplacer dans le menu

Le menu s'ouvre sur la liste des pages, à gauche.

| Action | Clavier | Manette |
| --- | --- | --- |
| Se déplacer | flèches | croix directionnelle ou stick gauche |
| Ouvrir une page, choisir | Entrée ou Espace | A (croix) |
| Modifier une valeur | ← → | ← → |
| Revenir à la liste des pages | Échap ou Retour arrière | B (rond) |
| Page précédente ou suivante | Page préc., Page suiv., Tab, Maj+Tab, Q, E | LB, RB (L1, R1) |
| Première ou dernière rangée | Début, Fin | |
| Revenir à **Par défaut** | Suppr | Y (triangle) |
| Chercher dans toutes les pages | Ctrl+F ou / | View (Create) |
| Fermer | F10, ou Échap sur la liste des pages | Menu (Options) |

La souris marche aussi : cliquez sur une rangée ou une valeur, faites défiler avec la molette.

## Quand un changement s'applique

Chaque rangée dit quand elle s'applique :

- **En direct** : tout de suite.
- **En direct, à la prochaine réinitialisation du rendu** : après une courte pause, le temps de refaire l'image. Ces rangées, et la génération d'images, attendent que vous ayez fini de changer : elles s'appliquent 1,5 s après le dernier changement, ou tout de suite avec **Appliquer**.
- **Prochain lancement** : au prochain démarrage du jeu. Une rangée changée pendant la partie porte **PROCHAIN LANCEMENT**. **Relancer le jeu** (page **Qualité du jeu**, et toute page où un changement attend), pressé deux fois en 5 s, relance le jeu tout de suite ; la progression non sauvegardée est perdue.

Une rangée verrouillée dit pourquoi, par exemple « Imposé par … pour cette session ; votre choix est gardé. » quand la commande du lanceur ou une variable la fixe. Les rangées non disponibles dans cette version sont repliées en bas de leur page, sous **Non disponible dans cette version**.

La plupart des rangées proposent d'abord **Par défaut**. Pour les réglages du jeu lui-même, c'est la valeur du jeu, comme sur la console ; pour ceux de Kelvaroq, c'est la valeur de la colonne Par défaut ci-dessous. Au premier lancement, le lanceur écrit les [réglages conseillés](recommendations.fr.md) pour ce PC.

## Quitter le jeu

**Quitter le jeu** se trouve sur la liste des pages, après la dernière page et avant la première.

1. Ouvrez le menu : il commence sur la liste des pages.
2. Allez sur **Quitter le jeu** : B à la manette, ou ↑ depuis la première page (↓ depuis la dernière) au clavier.
3. Validez avec A ou Entrée : le menu demande **Quitter ?**, avec **Non** choisi.
4. Choisissez **Oui** avec →, puis validez. Le jeu se ferme comme avec le bouton de fermeture de la fenêtre.

À la manette : B, A, →, A.

## Langue

**Langue de Windows**, English, Français, Español, Deutsch, Italiano, Português (Brasil), Русский. Le choix s'applique tout de suite et change aussi la langue du lanceur.

## À propos

Les crédits, et où sont les textes des licences des composants tiers : le dossier `licenses` de l'installation.
