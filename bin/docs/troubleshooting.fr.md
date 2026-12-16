# Dépannage

Le jeu s'arrête, se fige, montre des points orange ou manque de mémoire : ce que cela veut dire et quoi faire.

Chaque section part de ce que vous voyez. Pour enregistrer ce qui s'est passé dans un rapport à partager : [Journaux et rapports de plantage](crash-reports.fr.md).

## Le jeu s'arrête avec le code 4

**La carte graphique a été retirée par le pilote.** Le pilote a retiré la carte au jeu, après une réinitialisation ou une faute de la carte ; le jeu ne peut pas continuer. Avec un code propre à Windows au lieu du code 4, le panneau dit **la carte graphique a cessé de répondre (pilote réinitialisé ou carte perdue).**

1. Relancez. La session qui suit une carte perdue enregistre d'elle-même, une fois, le diagnostic détaillé de la carte ; son rapport dit alors ce que faisait la carte.
2. Si le jeu s'arrête encore, enregistrez le rapport depuis le panneau : voir [Signaler un problème](crash-reports.fr.md#signaler-un-problème). Son résumé du système contient les événements de Windows autour de la perte.
3. Si la vérification du PC dit que le pilote est ancien, mettez-le à jour. Sur une carte NVIDIA, **Réparer** aide aussi : voir [Pilote graphique](#pilote-graphique).

**Diagnostic détaillé de la carte** (Paramètres › Diagnostic, désactivé par défaut) l'enregistre à chaque session. C'est plus lent : ne l'activez que si on vous le demande.

## « Le jeu s'est figé, puis s'est arrêté au bout de 30 s »

L'image s'est figée, et le chien de garde du jeu lui-même l'a arrêté 30 secondes plus tard. Le rapport de plantage nomme une violation d'accès à ce moment : c'est ainsi que le chien de garde arrête le jeu, pas ce qui l'a figé.

- Pendant un benchmark, le panneau ajoute **Le gel est arrivé pendant un déplacement du benchmark entre deux zones.** Relancez le benchmark : ce qui a été préparé est gardé, la mesure suivante passe en général.
- En partie, relancez, puis enregistrez le rapport avec ce que vous faisiez.

## Des points orange la nuit

Des points orange vifs apparaissent autour des lumières la nuit. Une cause connue est **Mémoire partagée des surfaces** (F10 › Image), qui économise de la mémoire vidéo en la faisant partager entre surfaces de rendu.

| Carte | **Auto** | Que faire |
| --- | --- | --- |
| 8 à 10 Go | partage : le budget de la carte est sous 10 Go | si des points apparaissent : F10 › Image › Mémoire partagée des surfaces › **Désactivée** |
| 12 Go ou plus | ne partage pas | laissez **Auto** |

- Le réglage s'applique au prochain démarrage du jeu.
- **Désactivée** prend plus de mémoire vidéo : surveillez la ligne VRAM du panneau de performances (F9).
- Le lanceur a la même ligne : page du jeu › **Paramètres du jeu** › **Image** › **Avancé**, sous Mémoire.
- Forcée sur **Activée** avec une carte de 10 Go ou plus, le lanceur avertit en ambre : « Avec 10 Go ou plus, “Activée” peut laisser des points orange la nuit : Auto suffit. »
- Si des points restent avec **Désactivée**, signalez-le avec le lieu et l'heure du jeu.

## La carte graphique se remplit

Textures en retard, saccades et images de plus de 100 ms, avec la ligne VRAM de F9 proche de la taille de la carte. Le plus souvent sur les cartes de 8 Go.

- Sous 12 Go de mémoire vidéo, le lanceur conseille le profil Series S. Sur une carte de 8 Go, il tient le détail des textures entier : 5,6 à 6,2 Go mesurés, 6,5 Go au pic. Voir Series X et S.
- **Détail des textures** (F10 › Image) : un ou deux niveaux en dessous libèrent de la mémoire vidéo tout de suite.
- **Budget de streaming** (Paramètres › Général › Console et mémoire) : à baisser si la carte se remplit ; il s'applique au prochain lancement. En Series S, il ne descend jamais sous 3 500 Mo.
- **Budget de la carte graphique**, dans la même carte : à baisser pour une carte partagée avec d'autres programmes.
- Sans Resizable BAR, la recommandation du lanceur baisse d'un cran le budget de streaming et le détail des textures : activez-le dans le BIOS (la vérification du PC dit comment).
- Laissez **Mémoire partagée des surfaces** sur **Auto**, sauf si des points orange apparaissent.

Les valeurs que le lanceur choisit pour chaque carte : [Réglages conseillés](recommendations.fr.md).

## Les PC de 16 Go de mémoire

La vérification du PC (Paramètres › Matériel) a deux lignes pour eux.

- **Mémoire système** : sous 16 Gio, « Mémoire système faible. 16 Gio de RAM sont recommandés pour le chargement. »
- **Mémoire virtuelle** : « Jusqu'à … (RAM et fichier d'échange) ; une partie demande environ … ». Une partie demande environ 26 Go plus la mémoire de la carte (16 Go au plus), et au moins la RAM plus la mémoire de la carte plus 8 Go. Avec 16 Go de RAM et une carte de 8 Go : environ 34 Go, donc un fichier d'échange d'au moins 18 432 Mo.

Sous ce qu'une partie demande, Windows peut refuser de la mémoire et le jeu s'arrête, souvent pendant un chargement (code de sortie 6). La ligne dit alors quoi changer dans votre cas : pas de fichier d'échange, une taille fixe trop petite, un lecteur trop plein pour qu'il grandisse, ou le plafond de Windows. Le chemin : Démarrer › tapez « Afficher les paramètres avancés du système » › Performances : Paramètres › Avancé › Mémoire virtuelle : Modifier. Windows accepte le fichier d'échange sur n'importe quel lecteur.

Avant **Jouer**, la même vérification affiche « Windows risque de manquer de mémoire », avec **Jouer quand même**. Une fois que vous avez joué quand même, elle ne redemande plus tant que le lanceur reste ouvert.

## Pilote graphique

- **Pilote graphique**, dans la vérification du PC, donne la version et sa date. Un pilote NVIDIA s'affiche comme NVIDIA le publie (621.14, pas le 32.0.16.2114 de Windows). Un pilote de plus d'un an reçoit « Ce pilote date de … » : installez le dernier pilote du fabricant de la carte.
- Après une mise à jour du pilote, le lanceur affiche **Pilote graphique mis à jour** : « Les shaders préparés pour le pilote précédent ne servent plus. » Relancez la Préparation.
- Sur une carte NVIDIA, le profil de Kelvaroq est vérifié avant chaque partie et réappliqué s'il manque ou a changé. Si le moteur est rangé dans un autre profil NVIDIA, le lanceur demande **Reprendre le moteur ?**
- **Réparer** (Paramètres › Matériel › Profil NVIDIA recommandé) réapplique le profil, met de côté les caches du pilote trop gros ou périmés, et propose de retirer les restes d'anciennes installations. Les sauvegardes ne sont jamais touchées.
- **Cache du pilote du jeu** › **Vider…** (Paramètres › Stockage › Shaders et cache, cartes NVIDIA) met de côté le cache du pilote du jeu ; le pilote en refait un au prochain lancement, et l'ancien fichier est gardé (`.old`).

Le profil en détail : [Profil NVIDIA](nvidia-profile.fr.md).

## « Ce PC ne peut pas lancer le jeu »

Le moteur a vérifié le PC avant de démarrer le jeu et s'est arrêté (code de sortie 2). Le panneau donne sa phrase, sans **Relancer** : relancer ne change rien tant que la cause reste.

| Cause | Que faire |
| --- | --- |
| Windows antérieur à la build 19044 | **Jouer** et la Préparation ne lancent pas le moteur : « Windows 10 21H2 (build 19044) ou plus récent requis ». Installez la dernière mise à jour de fonctionnalités avec Windows Update : Windows 10 21H2/22H2, LTSC 2021, ou Windows 11 |
| « GPU incompatible. Fonctionnalités manquantes : … » | la carte n'a pas Direct3D 12 avec Shader Model 6.6, les mesh shaders ou Resource Binding Tier 3 : il faut une NVIDIA RTX série 20, une AMD Radeon RX série 6000, une Intel Arc ou plus récente. Mettez à jour le pilote graphique, puis regardez de nouveau Paramètres › Matériel |

## La Préparation s'arrête

- « La lecture des shaders du jeu s'est arrêtée (code …). »
- « Le moteur s'est arrêté deux fois pendant la préparation (… sur … faits). »

Relancez la Préparation : le travail fini est conservé. Si cela recommence, vérifiez que votre antivirus n'a pas bloqué `kelvaroq-engine.exe` (Sécurité Windows › Historique de protection). Autorisez-le, restaurez-le s'il a été mis en quarantaine, puis relancez.

Un antivirus peut aussi retirer un fichier du moteur. Le lanceur nomme alors ce qui manque avant le lancement (« Le moteur est introuvable. Extrayez tout le paquet dans un même dossier. », ou les shaders de remplacement, ou le runtime DirectX 12) : autorisez Kelvaroq dans l'antivirus, puis réinstallez-le.

## La fenêtre du lanceur devient noire ou grise

Après une partie dont la mémoire vidéo a débordé, ou une réinitialisation du pilote, la fenêtre du lanceur peut cesser de s'afficher. Elle se rouvre d'elle-même sur la même page : tout de suite si rien ne tourne, sinon à la fin du jeu, du benchmark, de la Préparation ou du travail en cours.

- Pendant l'attente : « La fenêtre ne peut plus s'afficher : le pilote graphique a été réinitialisé. Elle se rouvrira d'elle-même à la fin du travail en cours. »
- Ensuite : « La fenêtre a été rouverte : le pilote graphique avait été réinitialisé. »
- Après une deuxième perte de suite, la fenêtre s'affiche par le processeur.

Si le jeu s'est aussi arrêté, voir [La carte graphique se remplit](#la-carte-graphique-se-remplit).
