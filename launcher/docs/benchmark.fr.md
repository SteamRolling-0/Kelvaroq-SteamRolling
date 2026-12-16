# Benchmark et résultats

Mesurer un jeu sur ce PC avec l'outil de benchmark intégré, puis lire et comparer les résultats.

## Le benchmark intégré

**Benchmark**, à côté de **Jouer** sur la page d'un jeu, lance le jeu avec le benchmark intégré pour un lancement. Le dernier résultat s'affiche sous le bouton.

Créé par enzo_frnt et son équipe (licence MIT), adapté pour Kelvaroq. Une caméra scriptée survole six zones, à midi puis à 22 h, les mêmes sur chaque PC : Route des îles, Centre-ville, Côte, Route du port, Maison et Trajet rapide. À la fin, le jeu se ferme seul et les résultats s'ouvrent dans le lanceur.

Avant une première mesure :

- Préparez les shaders du jeu sur la page **Préparation**. Une mesure porte sur le jeu, pas sur la préparation des shaders ; une préparation partielle suffit.
- Si vous n'avez jamais passé les premiers écrans du jeu, lancez le jeu une fois et passez-les.

## Lancer une mesure

| Réglage | Choix | Effet |
| --- | --- | --- |
| **Sauvegarde** | **Sauvegarde du benchmark** (par défaut), **Mes sauvegardes**, **Sauvegarde importée** | la sauvegarde du benchmark (le monde ouvert, après le prologue) est la même pour tous : les résultats se comparent. Chaque mesure part d'une copie : vos sauvegardes ne sont jamais modifiées |
| **Passe de chauffe** | désactivée par défaut | un tour sans mesure d'abord : des résultats plus stables. Sans elle, comme dans le benchmark d'origine, deux mesures peuvent s'écarter de 3 % |
| **Réglages** | **Les vôtres**, **Carte graphique**, **Processeur** | les réglages du jeu pendant la mesure, plus bas |
| **Mesures** | 1, 2, 3, 4, 5, 10 | le parcours refait autant de fois dans la même partie ; le résultat donne la moyenne et l'écart |
| **Comparer des réglages** | **Comparer** | 2 à 4 configurations, chacune dans sa propre partie |
| **Mesure pure (sans panneau de performances)** | activée ou non | rien n'est dessiné sur les images mesurées ; la progression reste dans le lanceur |
| **Note** | texte libre | un overclocking, un undervolting, ce qui tournait à côté du jeu |

La carte donne la durée de la mesure, d'après les mesures précédentes de ce PC dès qu'il en a. Elle avertit quand d'autres programmes occupent plus de 15 % du processeur : fermez-les d'abord. **Lancer le benchmark** démarre le jeu.

**Importer une sauvegarde de benchmark…** prend une sauvegarde de votre choix : choisissez le dossier du jeu qui contient `saves`. Elle ne sert qu'au benchmark, jamais à vos parties ; **La retirer** l'enlève. Quand la sauvegarde du benchmark manque dans l'installation, **Réparer** la remet.

## Les trois mesures

| Réglages | Ce que la mesure utilise |
| --- | --- |
| **Les vôtres** | les réglages du jeu tels que vous les avez faits |
| **Carte graphique** | les mêmes sur chaque PC : 4K native, ray tracing là où la carte le permet, sans upscaler ni plafond d'images |
| **Processeur** | les mêmes sur chaque PC : 1280×720, upscaler en Performance (DLSS sur une carte RTX, FSR sinon), ray tracing coupé, sans plafond d'images |

**Carte graphique** et **Processeur** tournent en Series X, sans génération d'images, Reflex coupé, sur une copie de vos réglages : les vôtres reviennent à la partie suivante. Leurs résultats portent « Benchmark standard : Carte graphique » (ou Processeur) et ne remplacent jamais le résultat affiché sous le bouton.

## Pendant la mesure

- Le lanceur montre la zone et le temps restant ; le jeu aussi, sauf en mesure pure.
- Vos mods et script hooks sont mis de côté pendant la mesure et reviennent à la partie suivante. Les programmes qui s'injectent d'eux-mêmes (un trainer, un overlay, un ScriptHook lancé à part) restent : fermez-les avant. Voir [Mods](mods.fr.md).
- N'ouvrez pas de menu et ne changez pas de fenêtre : un écran en fondu arrête la mesure.
- **Benchmark : en attente du départ. Bougez la caméra (souris ou stick droit).** Une minute après que le jeu est prêt, le parcours n'a toujours pas démarré : bougez la caméra une fois.
- **Le benchmark attend** : le jeu affiche ses premiers écrans, pose une question, ou la caméra ne s'est pas tournée vers la route. Passez au jeu et faites-le vous-même : manette, clavier et souris répondent jusqu'à ce que le benchmark reprenne. Échap l'arrête.
- **Arrêter le jeu** met fin à la mesure. Dans une série, les mesures terminées sont gardées et celle en cours est abandonnée.

## Résultats

| Chiffre | Sens |
| --- | --- |
| **FPS moyen** | toutes les images mesurées |
| **1 % bas** | la cadence du 1 % d'images les plus lentes |
| Images de plus de 100 ms | les à-coups que l'on voit, avec le plus long |
| **Moyenne des zones** | la moyenne des chiffres des zones |
| p95, p99 | temps d'image, en ms |

FPS et temps d'image ne comptent que les images du jeu. Avec la génération d'images, les images affichées par seconde sont données à part : « Images affichées avec la génération d'images ». **Shaders : prêts**, ou combien le pilote en a compilé pendant la mesure.

Un tableau donne chaque zone : **FPS moyen**, p95, p99, images de plus de 100 ms et ses temps d'image. Sous les chiffres :

- l'écart depuis la dernière mesure comparable (mêmes réglages, sauvegarde, carte et pilote), « sous le bruit » quand il est plus petit que l'écart entre deux mesures identiques, ou ce qui diffère de la mesure précédente ;
- en ambre, un pilote encore occupé ou d'autres programmes au-dessus de 15 % du processeur pendant la mesure : refaites-la.

Boutons : **Ouvrir le dossier de la partie**, **Copier le résumé**, **Mesures passées**. Chaque mesure garde ses fichiers dans `%APPDATA%\Kelvaroq\benchmarks\<date>`.

### Séries

Avec **Mesures** au-dessus de 1, le résultat est la moyenne des mesures complètes ± écart type, suivie de chaque mesure.

### Comparer des réglages

1. Cliquez sur **Comparer** dans la carte du benchmark. La première colonne, **Actuelle**, porte vos réglages : la référence.
2. **Ajouter** jusqu'à trois configurations : mise à l'échelle et son mode, génération d'images et son générateur, ray tracing, **Résolution de sortie**.
3. **Zones** : **2 zones**, assez pour départager des réglages, ou toutes.
4. **Lancer la comparaison**. Le lanceur relance le jeu pour chaque configuration.
5. **Réglages comparés** les classe sur les images rendues par le jeu ; « ≈ » marque moins de 2 % d'écart, dans le bruit. Avec la génération d'images, les images affichées sont à côté.
6. **Appliquer celle-ci** écrit une configuration dans les réglages du jeu. D'ici là, les vôtres ne changent pas.

## Captures

Au premier passage mesuré de chaque zone, le moteur prend une capture au quart du vol (midi) et aux trois quarts (nuit) : au même endroit sur chaque PC et dans chaque version.

- Les résultats montrent une rangée par zone, avec l'heure du jeu sous chaque capture. Un clic l'agrandit ; Échap la ferme ; **Ouvrir dans la visionneuse** la passe à Windows.
- **Comparer**, dans l'historique, met les captures de deux mesures côte à côte, zone par zone ; un côté vide indique « Pas de capture ».
- Elles restent dans le dossier de la partie (`shots\`), ne partent jamais dans un rapport, et le lanceur ne les efface jamais.

## Environnement

Lu avant et pendant la partie, sans rien demander ; ce qui ne se lit pas est laissé de côté.

| Ligne | Contenu |
| --- | --- |
| **Fréquences GPU au repos** | fréquences du cœur et de la mémoire juste avant la partie |
| **Fréquences GPU en charge** | pendant les vols mesurés : la médiane, avec la plus basse et la plus haute |
| **Mode d'alimentation** | Utilisation normale, Performances élevées, Performances optimales, Économies d'énergie ou Autre ; jamais le nom du mode |
| **Processus au départ** | le nombre de processus au début de la mesure |

Les fréquences ne sont lues que sur les cartes NVIDIA, par la bibliothèque du pilote lui-même, qui ne change rien à la carte.

## Note

Jusqu'à 500 caractères sur 4 lignes, écrite sur la carte de départ, sous les résultats, ou plus tard depuis l'historique. Une série ou une comparaison a une seule note pour toutes ses mesures. Elle reste sur ce PC.

## Mesures passées

**Mesures passées** liste chaque mesure de ce PC : date, version, console, réglages, résultat (**Terminé**, **Interrompu**, **Plantage**) et durée.

- **Masquer les interrompus** cache les mesures qui n'ont pas abouti.
- **Comparer** : cochez deux mesures complètes. La comparaison donne l'écart, les réglages qui diffèrent et les captures côte à côte.
- **Évolution** s'affiche à partir de deux mesures complètes.
- **Exporter (CSV)** écrit tout l'historique.

La vue **Communauté**, les statistiques par famille de carte, n'est plus affichée : le lanceur n'envoie aucun résultat.

## Vos résultats restent sur ce PC

Rien n'est envoyé, pas même automatiquement : les résultats, les captures et la note restent dans le dossier de la partie et dans **Mesures passées**. Pour partager un résultat, utilisez **Exporter (CSV)**, ou **Signaler un problème**, dont l'élément **Dernière mesure du benchmark** contient les journaux et les résultats de la mesure, et joignez vous-même le fichier à votre message. Voir Vos données.

## Quand une mesure s'arrête

Les résultats disent ce qui s'est passé, où (avant le monde ouvert, pendant la chauffe, ou dans une zone) et quoi faire ; quand le benchmark arrête une mesure, il donne aussi son code, pour un rapport. Les zones mesurées avant l'arrêt sont données à titre indicatif.

| Message | Que faire |
| --- | --- |
| Le jeu s'est figé … s : le benchmark a perdu sa route et arrêté la mesure. | relancez : ce qui a été préparé est gardé, la mesure suivante passe en général. Si elle s'arrête encore dans la même zone, ce PC y est trop lent : baissez les réglages graphiques |
| Le jeu s'est figé à un point de mesure : le benchmark refuse la mesure. | relancez |
| Le benchmark a arrêté la mesure. | suivez la ligne en dessous : changez de sauvegarde (celle du benchmark, ou une partie à pied, dehors, hors mission), libérez de la place sur le disque, ou relancez ; si cela revient au même endroit, enregistrez un rapport |
| Le module du benchmark n'a pas pu se préparer. | réinstallez Kelvaroq ; si cela revient, enregistrez un rapport |
| Jeu figé : aucune image pendant 12 s. / Vol bloqué. / Parcours bloqué. | le jeu a été arrêté : relancez ; si cela revient au même endroit, enregistrez un rapport |
| Le jeu n'a pas atteint le monde ouvert en 15 minutes. | de même |
| Le jeu n'est jamais arrivé dans le monde ouvert : le benchmark demande une sauvegarde après le prologue. | choisissez **Sauvegarde du benchmark**, ou une sauvegarde après le prologue |
| Mesure arrêtée avant la fin. | relancez pour une mesure complète |
| Passage en pause : le jeu vous attendait. | jouez une fois normalement jusqu'après ce point, puis relancez le benchmark |
| Images de la partie illisibles : pas de mesure. | relancez ; si cela revient, enregistrez un rapport |
| La sauvegarde du jeu a échoué : son écran d'erreur couvre l'image. | un programme surveille sans doute le dossier (synchronisation, antivirus) : excluez `%APPDATA%\Kelvaroq\benchmarks`, puis relancez |
| Le jeu s'est fermé avant la fin. | relancez et laissez le jeu ouvert : il se ferme seul à la fin |
| Le jeu s'est arrêté sur une erreur. | enregistrez le rapport d'erreur qui s'ouvre, puis relancez |
| Échec : le hook du benchmark n'a pas pu démarrer. | fermez tout programme qui s'injecte dans les jeux (un trainer, un overlay, un ScriptHook lancé à part), puis relancez le benchmark. Le détail est dans `shvi\shvi.log`, dans le dossier de la partie |

Pour le rapport lui-même : [Journaux et rapports de plantage](crash-reports.fr.md).
