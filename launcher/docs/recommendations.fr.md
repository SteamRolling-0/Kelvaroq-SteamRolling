# Réglages conseillés

Voir ce que le lanceur conseille pour votre PC, comment il le choisit, et l'appliquer à un jeu.

## Ce que choisit le lanceur

D'après la carte graphique, sa mémoire vidéo et la mémoire du PC, le lanceur choisit un ensemble de réglages pour ce PC. Rien n'est choisi tant que la carte ou la mémoire est inconnue.

- **Premier démarrage.** À la deuxième étape, une fois le matériel connu, le lanceur les applique : la console des nouveaux jeux, les deux budgets de mémoire et l'image. Une console choisie à cette étape reste la vôtre.
- **Un jeu ajouté plus tard** part de l'image conseillée pour ce PC.
- **En jeu**, **Réglages conseillés** dans le menu en jeu (F10) applique la même image. Voir [Menu en jeu](f10-menu.fr.md).
- **Sur la page d'un jeu**, **Paramètres du jeu** montre ce qui s'en écarte, réglage par réglage.

## Sur la page d'un jeu

Sous **Paramètres du jeu** :

- En haut, **Conforme à la recommandation**, ou **3 écarts avec la recommandation** avec **Rétablir**.
- Dans la colonne des catégories, un nombre ambre compte les écarts de **Image**, **Mise à l'échelle et génération d'images** et **Lancer de rayons**.
- Un réglage qui s'écarte porte un point ambre et, en dessous, **Recommandé :** avec la valeur et **Appliquer**, pour ce réglage seul. La raison, quand elle aide, s'affiche sous le pointeur. La notification qui suit peut l'annuler.
- **Préréglages** › **Réglages conseillés** applique l'image conseillée d'un coup, sans aperçu. Il est coché tant que le jeu l'utilise.

Les deux budgets de mémoire sont ceux du lanceur, pour tous les jeux : ils comptent dans le nombre d'écarts en haut, et se règlent dans Paramètres › Général › **Console et mémoire**.

## Optimiser pour ce PC

**Rétablir** ouvre **Optimiser pour ce PC**, un aperçu : rien ne change avant que vous appliquiez.

1. Chaque ligne est un réglage qui changerait : sa valeur actuelle → la valeur conseillée, avec une raison courte quand elle aide (**carte de 16 Go**, **carte NVIDIA**). Les lignes vont par effet : mise à l'échelle, mode de mise à l'échelle, lancer de rayons, génération d'images, textures, images par seconde, puis console, Reflex, budgets de mémoire et affichage.
2. Toutes les lignes sont cochées. Décochez ce que vous voulez garder : **Tout appliquer** devient **Appliquer la sélection**.
3. **Déjà au bon niveau :** liste les réglages déjà à leur valeur conseillée.
4. Après l'application, une notification dit combien de réglages ont changé. Son bouton **Annuler** remet les valeurs d'avant.

Une autre console remet les shaders de ce jeu à préparer : chaque console a son propre cache.

Sur l'**Aperçu** du jeu, un bandeau dit **Vos réglages sont plus lourds que ceux recommandés pour cette carte graphique** quand :

- le jeu tourne sans mise à l'échelle à une sortie de 1440 lignes ou plus alors qu'une mise à l'échelle est conseillée (**Aucune mise à l'échelle en 3840 × 2160.**), sauf si la base de votre dernière partie atteint déjà la cible ci-dessous ;
- ou votre dernière partie a tourné sous 30 i/s avec un réglage plus lourd que le conseillé (**Dernière partie : 24 i/s.**).

Son bouton **Optimiser…** ouvre le même aperçu. La croix ferme le bandeau jusqu'au prochain démarrage du lanceur.

## Réglages concernés

| Réglage | Conseillé |
| --- | --- |
| **Console** | Series X avec 12 Go de mémoire vidéo et 16 Go de mémoire ou plus ; Series S sinon |
| **Mise à l'échelle** | DLSS sur une carte NVIDIA RTX, FSR sur les autres cartes |
| **Mode de mise à l'échelle** | d'après la cadence de base, plus bas |
| **Génération d'images** | Désactivée, sauf ×2 pour une base de 40 à 45 i/s en Series X, plus bas |
| **Lancer de rayons** | Activé avec une carte DXR 1.1, désactivé sans |
| **Détail des textures** | **Entier** dès 8 Go de mémoire vidéo, **2 niveaux en dessous** sous 8 Go |
| **Images par seconde** | 60 i/s en gammes haute et moyenne, 30 i/s en gamme d'entrée et en dessous |
| **NVIDIA Reflex** | Activé avec une carte NVIDIA |
| **Budget de streaming** | selon la gamme, plus bas |
| **Budget de la carte graphique** | **Toute la carte** |
| **Affichage** | **Plein écran fenêtré** sur l'écran principal à sa taille native, avec la vue élargie sur un écran plus large que 16:9 |

L'image conseillée a aussi une résolution de sortie : la plus grande taille testée sur cette console qui tient dans l'écran principal, 2560 × 1440 au plus en Series S. Le premier démarrage, **Préréglages** › **Réglages conseillés** et F10 l'appliquent ; **Optimiser pour ce PC** ne la liste pas.

## Gammes

Paramètres › Matériel affiche la gamme sous **Gamme de performances** ; un PC sous la gamme d'entrée y figure comme d'entrée.

| Gamme | Mémoire vidéo et mémoire | Console | Images par seconde | Budget de streaming |
| --- | --- | --- | --- | --- |
| Haute | 16 Go et 32 Go ou plus | Series X | 60 i/s | **Celui du jeu** |
| Moyenne | 12 Go et 16 Go ou plus | Series X | 60 i/s | 5 000 Mo ; **Celui du jeu** dès 16 Go de mémoire vidéo |
| D'entrée | 8 Go et 16 Go ou plus | Series S | 30 i/s | **Celui du jeu** |
| Sous l'entrée | moins | Series S | 30 i/s | 3 500 Mo |

Sans Resizable BAR, le budget de streaming et le détail des textures suivent la tranche de mémoire vidéo du dessous : 16 Go comptent comme 12, 12 comme 10, 10 comme 8, 8 comme moins de 8. Une carte de 12 Go sans Resizable BAR reçoit 4 000 Mo en Series X.

Un budget de streaming choisi dans Paramètres › Général reste le vôtre. Celui que pose la recommandation la suit à chaque démarrage.

## Mode de mise à l'échelle et génération d'images

La base est la cadence sans génération d'images. Le lanceur choisit le mode de mise à l'échelle le plus fin dont la base tient la cible.

1. **Cible.** 45 i/s en Series X, où le jeu tourne à 60. 30 i/s en Series S, où il tourne à 30 ; une base de 28,5 compte comme la tenant.
2. **Modes.** Du plus fin : DLAA (natif avec FSR), Qualité, Équilibré, Performance. Seulement les modes qui rendent 720 lignes ou plus : en 1080p, DLAA ou Qualité. Jamais Ultra performance.
3. **Choix.** Le mode le plus fin dont la base atteint la cible. Un mode plus fin reste aussi quand sa base fait 30 i/s ou plus et que le mode le plus léger gagnerait moins de 10 %. Sinon, le mode le plus léger permis.
4. **Génération d'images.** ×2 seulement quand la base du mode choisi est entre 40 et 45 i/s, sur une carte qui fait le ×2. Sinon désactivée, et jamais en Series S. La mémoire vidéo seule ne l'active jamais.

D'où vient la base :

- **Après une partie sur cette carte** : la base mesurée pendant votre dernière partie, sur 2 minutes ou plus de jeu dans le monde avec les mêmes réglages (menus et chargements exclus), sur la console conseillée, et avec le lancer de rayons activé quand il est conseillé. Les autres modes sont déduits de cette mesure.
- **Avant** : une estimation pour la famille de la carte, tirée des résultats de benchmark. Une carte hors de la liste suit sa gamme.

Dans les deux cas, la base n'est jamais comptée au-dessus de la cadence du jeu lui-même. Après chaque partie, la mesure peut changer le mode conseillé, et le nombre d'écarts suit.

Quand la génération d'images est activée et que la base est trop faible (votre dernière partie sous 30 i/s sans génération ; sans mesure encore, une carte de 8 Go ou moins), la page du jeu le dit sous le réglage, par une ligne **Base trop faible**. Voir Mise à l'échelle et génération d'images.
