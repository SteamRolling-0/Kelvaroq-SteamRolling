# Journaux et rapports de plantage

Trouver les journaux, lire ce que dit le lanceur après un arrêt, et enregistrer un rapport à partager si vous le souhaitez.

## Où sont les journaux

Tout est dans `%APPDATA%\Kelvaroq` : Paramètres › Diagnostic › **Dossier des journaux** › **Ouvrir**.

| Fichier | Contenu |
| --- | --- |
| `session.log` | la sortie du moteur pendant la dernière partie |
| `session-previous.log` | la même, pour la partie d'avant |
| `engine.log`, `engine.*.log` | le journal propre du moteur, et ses quatre sessions précédentes |
| `launcher.log` | le lanceur : ses démarrages, les jeux lancés, ce qu'il a changé |
| `precompile.log`, `precompile-engine.log` | la Préparation : ses résultats et les messages du moteur |
| `crash-<date>.txt` | le rapport de plantage du moteur, un par arrêt anormal |
| `crash-<date>.dmp` | l'instantané mémoire de cet arrêt |
| `launcher-crash-<date>.txt` | le rapport de plantage du lanceur lui-même |
| `benchmarks\<date>\` | chaque mesure du benchmark, avec les journaux du benchmark et de ScriptHook |

Les 20 rapports de plantage les plus récents sont gardés, chacun avec son instantané ; les plus anciens sont effacés. Sauvegardes, caches et mods sont dans `%LOCALAPPDATA%\Kelvaroq`.

## Les réglages du diagnostic

Paramètres › **Diagnostic** :

| Réglage | Effet |
| --- | --- |
| **Exporter les diagnostics** | ouvre **Créer un rapport de diagnostic** : les mêmes éléments que plus bas, enregistrés dans un ZIP qui reste sur ce PC |
| **Journal de session** | garde les journaux des deux dernières parties, pour les rapports de plantage. Activé par défaut |
| **Fenêtre du journal** | ouvre le Journal à chaque partie. Désactivé par défaut ; **Ouvrir** l'affiche tout de suite |
| **Diagnostic détaillé de la carte** | en cas de pertes de la carte graphique : le rapport dit alors ce qu'elle faisait. Plus lent ; désactivé par défaut |
| **Dossier des journaux** | **Ouvrir** montre `%APPDATA%\Kelvaroq` |
| **Vider les journaux** | efface les journaux et les rapports de plantage ; réglages, sauvegardes et caches restent |

Dans une invite de commandes, `Kelvaroq.exe --dump-logs [dossier]` enregistre le diagnostic sans ouvrir la fenêtre.

## Fenêtre du journal

Les lignes du moteur, en direct pendant une partie, dans le thème et la langue du lanceur.

- Chaque ligne : son heure locale, son niveau en couleur (Infos, Avertissements, Erreurs), sa source abrégée et son texte.
- Par défaut, l'essentiel : préparation des shaders, mods et script hooks chargés, réglages appliqués, fenêtre et écran du jeu, avertissements et erreurs. **Détails techniques** ajoute les chiffres d'image de chaque seconde, chaque shader remplacé et le tableau de démarrage du moteur.
- Les filtres par niveau, la recherche (Ctrl+F), **Copier** (la sélection, sinon les lignes affichées), **Enregistrer…** (toutes les lignes, en texte), le dossier des journaux et **Suspendre le défilement**. Remonter dans la liste le suspend aussi.
- Son en-tête dit où en est la partie : **Préparation des shaders** N / M, **Démarrage…**, **En jeu**, **Arrêté (code N)** avec la raison.
- Hors partie, **Ouvrir** montre la dernière partie (`session.log`). **En jeu**, sur le bouton Jouer, l'ouvre en un clic.
- Une erreur l'ouvre d'elle-même : réduite tant que le jeu s'affiche, au premier plan quand la partie s'arrête sur une erreur.

Le journal brut reste dans `session.log`.

## « Le jeu s'est arrêté »

Quand une partie se termine avec un code autre que 0, le lanceur ouvre un panneau.

- Le jeu, sa durée, et le code de sortie.
- La cause en clair, puis la phrase du moteur (« Rapport : … ») et le chemin du rapport de plantage.
- **Relancer**, **Ouvrir le rapport**, **Copier un résumé** (versions, cause, code et durée : ni chemin, ni nom), **Dossier des journaux**.
- « Vos sauvegardes d'avant cette session sont conservées dans l'historique des sauvegardes. »
- **Fin du journal du moteur** : les dernières lignes de `session.log`.
- Les éléments d'un rapport à enregistrer : voir [Signaler un problème](#signaler-un-problème).

| Code de sortie | La cause, telle que le panneau la dit |
| --- | --- |
| 0 | le jeu s'est fermé normalement. |
| 1 | le moteur n'a pas pu démarrer : un fichier ou un dossier manque ou est refusé. |
| 2 | ce PC ou cette version de Windows ne convient pas au moteur. |
| 3 | le moteur a planté sur une erreur inattendue. |
| 4 | la carte graphique a été retirée par le pilote. |
| 5 | le jeu ne répondait plus et a été fermé. |
| 6 | la mémoire du PC a manqué (mémoire système ou mémoire vidéo). |

Les codes qui viennent de Windows plutôt que du moteur :

| Code | La cause |
| --- | --- |
| `0xC0000005`, `0xC0000374`, `0xC00000FD` | le moteur s'est arrêté sur une erreur d'accès à la mémoire. |
| `0xC0000135`, `0xC0000142`, `0xC000007B` | une bibliothèque (DLL) manque ou n'a pas pu se charger. |
| `0xC000013A` | la partie a été fermée de l'extérieur. |
| `0x887A0005`, `0x887A0006`, `0x887A0007`, `0x887A0020` | la carte graphique a cessé de répondre (pilote réinitialisé ou carte perdue). |

- Après un gel que le chien de garde du jeu a arrêté, la cause indique « le jeu s'est figé, puis s'est arrêté au bout de 30 s. », quel que soit le code.
- Sur le code 2, le titre devient **Ce PC ne peut pas lancer le jeu**, avec la phrase du moteur et sans **Relancer** : relancer ne change rien tant que la cause reste.
- Quand le déblocage de la génération multiple a été coupé après l'arrêt, le panneau le dit, avec **Réactiver**.

Que faire selon la cause : [Dépannage](troubleshooting.fr.md).

## Le rapport de plantage

**Ouvrir le rapport** ouvre `crash-<date>.txt`. Ses premières lignes :

```
cause: crash|device-removed|hang|out-of-memory|unsupported|other
code: 0x…
engine: kelvaroq <version> <commit>
console: series-x|series-s
time: <date et heure, UTC>
summary: <une phrase>
```

- `summary` est la phrase du moteur, en anglais. Quand un mod a agi sur le jeu, elle ajoute « A game mod was active: … ». Quand des DLL d'autres programmes étaient dans le jeu (un trainer, un overlay, un mod ou un script hook choisi par vous), elle ajoute « Third-party modules in the game: … » : l'arrêt peut venir d'eux.
- Après une ligne vide, le détail : la carte graphique et son pilote, le fil qui s'est arrêté, chaque module tiers et mod du jeu, l'exception, une courte pile d'appels et les 200 dernières lignes du journal.
- À côté, `crash-<date>.dmp`, un instantané mémoire de 24 Mo au plus. Il n'y en a pas pour une erreur de démarrage ni pour un PC refusé.

Les mods qui provoquent des arrêts : [Mods](mods.fr.md).

## Signaler un problème

**Signaler un problème** est le drapeau en haut du lanceur. Il est aussi sur la page d'un jeu, et **Exporter les diagnostics**, dans Paramètres › Diagnostic, ouvre la même fenêtre. Après un arrêt, le panneau « Le jeu s'est arrêté » a les mêmes éléments. Rien n'est envoyé : le rapport est un ZIP qui reste sur ce PC jusqu'à ce que vous le partagiez vous-même.

| Élément | Contenu |
| --- | --- |
| **Journal du moteur** | les journaux de la dernière session et de la précédente |
| **Dernière mesure du benchmark** | les journaux du benchmark et de ScriptHook, et les résultats |
| **Journaux de plantage** | les rapports de plantage trouvés |
| **Journaux de préparation des shaders** | résultats de la préparation et messages du moteur |
| **Journal du lanceur** | démarrages du lanceur, sessions et profil moteur utilisé |
| **Export du moniteur de performances** | le dernier CSV enregistré depuis le moniteur |
| **Résumé du système** | GPU, pilote, Windows, mémoire, vérification du PC, réglages de Kelvaroq et du jeu |

Depuis le drapeau ou la page d'un jeu, le journal du moteur, les journaux de préparation des shaders, le journal du lanceur et le résumé du système sont cochés. Après un arrêt, et dans **Créer un rapport de diagnostic** (Paramètres › Diagnostic), tout élément trouvé est coché.

1. Cochez ce que vous avez vu (Zones noires, Saccades, Scintillement, Son, Plantage) et décrivez-le sous **Décrivez le problème (facultatif)**, ou **Que faisiez-vous ? (facultatif)** après un arrêt. N'indiquez rien de personnel.
2. Choisissez les éléments.
3. **Enregistrer le rapport…** écrit un seul ZIP dans le dossier choisi ; son `README.txt` liste ce qui a été laissé de côté. **Afficher dans le dossier** le montre ensuite, et **Dossier des journaux** ouvre `%APPDATA%\Kelvaroq`.
4. Pour demander de l'aide, joignez vous-même le ZIP à votre message dans l'espace des testeurs. Le partager, c'est votre choix : c'est un simple ZIP, que vous pouvez relire avant.

Les rapports qu'une version antérieure gardait pour les envoyer restent sur ce PC et ne partent jamais.

### Ce qui est masqué

Les chemins privés, les noms d'utilisateur et d'ordinateur et les jetons sont masqués ; d'un long journal, seule la fin est gardée. Les adresses e-mail deviennent `[e-mail]` ; un lien ne garde que son site ; les adresses IP et les identifiants sont masqués. Les fichiers de jeu et les sauvegardes ne sont jamais inclus.

Ce qui quitte encore le PC, et ce que deviennent les envois des versions antérieures : Vos données.
