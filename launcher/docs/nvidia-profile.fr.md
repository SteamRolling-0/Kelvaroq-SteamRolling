# Profil NVIDIA et Réparer

Savoir ce que le profil du pilote NVIDIA règle pour le moteur, comment il reste en place, et ce que fait Réparer.

## Le profil

Avec une carte NVIDIA, le lanceur donne au moteur son propre profil dans les réglages du pilote NVIDIA, nommé **Kelvaroq**. C'est la carte **Profil NVIDIA recommandé** de Paramètres › Matériel. L'outil qui l'écrit, `kelvaroq-nvprofile.exe`, est à côté du lanceur.

Le profil contient `kelvaroq-engine.exe` et les exécutables des jeux de votre bibliothèque, et seulement les réglages mesurés pour le moteur :

| Réglage | Valeur | Pourquoi |
| --- | --- | --- |
| Espace d'adresses du tas de shaders | 1 Gio, au lieu des 512 Mio par défaut du pilote en DirectX 12 | plus de place pour les shaders, ceux du lancer de rayons compris |
| Taille du cache de shaders du pilote | 10 Go | le pilote ouvre tout son cache de shaders à chaque démarrage ; un cache plus petit garde cette mémoire basse, et les pipelines du moteur lui laissent peu à compiler |

Changer les réglages du pilote demande les droits d'administrateur : Windows peut les demander une fois. Les profils propres à NVIDIA ne sont jamais modifiés.

| Commande | Ce qu'elle fait | Par défaut |
| --- | --- | --- |
| **Tenir le profil à jour** | Activé : le profil est appliqué, et vérifié avant chaque partie. Désactivé : il est retiré du pilote, dont les propres réglages s'appliquent. | Activé |
| **Appliquer maintenant** | Applique le profil tout de suite. | — |
| **Retirer le profil** | Supprime le profil Kelvaroq du pilote, et rien d'autre. | — |
| **Réparer** | Voir [Réparer](#réparer) plus bas. Grisé pendant une partie. | — |

La ligne sous l'interrupteur donne l'état :

- **Appliqué : le moteur et vos jeux l'utilisent dès leur prochain lancement.**
- **Appliqué avant le lancement du prochain jeu.**
- **Absent ou modifié dans le pilote.**
- **Windows n'a pas donné les droits administrateur : le profil n'est pas appliqué. Appliquez-le d'ici quand vous voulez.**
- **Désactivé : les réglages du pilote lui-même s'appliquent.**
- **Le moteur est dans le profil NVIDIA « … » : les réglages de Kelvaroq ne s'y appliquent pas.**

## Avant chaque partie

Le pilote peut perdre le profil sans que le lanceur le voie : une installation propre du pilote, des réglages NVIDIA remis à zéro ou importés. Tant que **Tenir le profil à jour** est activé, le lanceur relit donc le pilote avant chaque partie (en lecture seule) et vérifie trois choses : le profil est là, le moteur y est, chaque réglage a sa valeur.

- Quelque chose d'absent ou de modifié, ou les jeux de la bibliothèque changés depuis la dernière fois : le profil est réappliqué avant la partie.
- Droits d'administrateur refusés auparavant : le lanceur ne redemande pas, et le dit en une ligne : **Profil NVIDIA de Kelvaroq absent ou modifié : Paramètres › Matériel › Réparer.**
- Aucun pilote NVIDIA ne répond : rien n'est vérifié.

La partie démarre dans tous les cas. Ce que la vérification a trouvé va dans `launcher.log`, et les rapports de plantage portent l'état du profil.

## Le moteur dans un autre profil

Un autre outil peut ranger `kelvaroq-engine.exe` dans un profil à lui. Les réglages de Kelvaroq n'atteignent alors plus le moteur. Avant une partie, une fois par démarrage du lanceur, celui-ci demande **Reprendre le moteur ?** : *Il est rangé dans le profil NVIDIA « … », où les réglages de Kelvaroq ne s'appliquent pas.*

- **Reprendre** range le moteur dans le profil Kelvaroq, puis la partie démarre.
- **Laisser** ne change rien, et la partie démarre.

Le moteur n'est jamais déplacé sans votre accord. Les rapports de plantage ne portent jamais le nom de l'autre profil.

## Réparer

Paramètres › Matériel, dans la carte du profil NVIDIA. **Réparer** suit ces étapes, puis résume ce qu'il a fait :

1. **Le profil** est réappliqué, tant que **Tenir le profil à jour** est activé. Désactivé, il est laissé tel quel.
2. **Les caches du pilote** du moteur trop gros pour ce PC, ou périmés (faits pour un moteur précédent), sont mis de côté : renommés `.old`, pas supprimés. Le pilote en refait de nouveaux.
3. **Les anciennes installations** : le lanceur cherche dans `%LOCALAPPDATA%`, `%APPDATA%` et `%LOCALAPPDATA%\Programs` ce qu'ont laissé des installations précédentes : le dossier d'un moteur, son cache, son dossier de données. Elles sont reconnues à leur contenu, jamais à un nom. S'il en trouve, il demande **Retirer les anciennes installations ?** : *Dossiers : 2 (3,1 Gio). Les sauvegardes restent en place.* **Retirer** ou **Garder**.
4. **Le moteur dans un autre profil** : **Reprendre le moteur ?**, comme plus haut.

Le résumé tient en une notification : **Profil NVIDIA réappliqué.** ou **Profil NVIDIA déjà en place.**, puis **Caches du pilote mis de côté : 1.**, **Anciennes installations retirées : 2 (3,1 Gio).**, **Sauvegardes laissées en place.**, ou **Rien à réparer.**

> Réparer ne touche jamais une sauvegarde. Chaque dossier `saves` et `storage`, et chaque copie des sauvegardes faite avant un déplacement de dossier, reste en place, avec les dossiers qui le contiennent.

Jamais pris pour une ancienne installation : les dossiers actuels de Kelvaroq, les dossiers choisis dans Paramètres › Stockage, le dossier du lanceur, ceux des jeux et le dossier temporaire de Windows. Rien n'est retiré pendant qu'un moteur tourne (**Anciennes installations non retirées : un moteur tourne.**). Chaque dossier est revérifié juste avant son retrait, et un fichier occupé reste (**Retrait incomplet, fichiers occupés : 1.**).

## Le fichier du cache de shaders du pilote

Le pilote NVIDIA garde les shaders compilés du moteur dans un fichier de `%LOCALAPPDATA%\NVIDIA\DXCache` et le projette en entier en mémoire à chaque démarrage. Les 10 Go du profil ne réduisent pas un fichier déjà là. Après chaque partie ou préparation des shaders, quand aucun moteur ne tourne, le lanceur met le fichier du moteur de côté quand il dépasse le seuil de ce PC, ou quand le cache de shaders du moteur a changé avec une nouvelle version.

| Mémoire du PC | Seuil |
| --- | --- |
| 16 Go ou moins, ou inconnue | 8 Go |
| jusqu'à 32 Go | 16 Go |
| plus de 32 Go | 32 Go |

Un fichier mis de côté est supprimé 7 jours plus tard, à un démarrage du lanceur. Seuls les fichiers du moteur sont touchés, à leur nom exact.

Paramètres › Stockage › Shaders et cache › **Cache du pilote du jeu** › **Vider…** le met de côté tout de suite : *Le pilote graphique en refait un au prochain lancement. L'ancien fichier est gardé (.old).*

## Sans carte NVIDIA

Avec une carte AMD ou Intel, il n'y a ni profil, ni carte **Profil NVIDIA recommandé**, ni bouton **Réparer**, ni ligne **Cache du pilote du jeu**. Les propres réglages du pilote s'appliquent.
