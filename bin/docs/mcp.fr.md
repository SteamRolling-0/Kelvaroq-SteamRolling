# Serveur MCP de Kelvaroq

English: [mcp.md](mcp.md)

## Ce que c’est

`kelvaroq-cli mcp` démarre un serveur MCP local pour un client d’IA.

- Transport : entrée et sortie standard seulement. Un message JSON-RPC 2.0 par ligne. Les journaux du serveur vont sur
  la sortie d’erreur.
- Aucun réseau : le serveur n’ouvre ni écoute ni socket. Un test du code source l’interdit.
- Versions du protocole, de la plus récente à la plus ancienne : `2025-06-18`, `2025-03-26`, `2024-11-05`. Un client
  qui en demande une autre reçoit la plus récente.
- Aucun état propre. Chaque outil exécute une commande du lanceur : `Kelvaroq.exe --cli <commande> --json --origin
  agent`. Le lanceur est le `Kelvaroq.exe` à côté de `kelvaroq-cli.exe`, jamais un autre.
- Le lanceur démarre avec un environnement nettoyé : `KELVAROQ_*`, `BENCHMARK_*`, `COR_*`, `CORECLR_*`, `DOTNET_*` et
  `__COMPAT_LAYER` sont retirés.
- Le serveur n’ouvre aucun fichier. Le lanceur ne lit que le dossier de Kelvaroq (`%APPDATA%\Kelvaroq`). Les identifiants sont vérifiés avant tout chemin,
  les liens sont refusés, et les dossiers du joueur sont masqués dans ce que reçoit l’IA (`%KELVAROQ%`,
  `%LOCALAPPDATA%`, `%APPDATA%`, `%USERPROFILE%`).

La ligne de commande derrière chaque outil est décrite dans [cli.md](cli.md).
La lecture hors ligne des notes de version (`kelvaroq-cli changelog`) est réservée à la ligne de commande.

## Installer

1. Dans Kelvaroq, activez Paramètres › Agents IA › Autoriser les agents IA. C’est coupé tant que vous ne l’activez
   pas. La variable `KELVAROQ_MCP=0` ferme la page, le serveur et toute commande d’agent (`agent_unavailable`), même
   avec un choix déjà enregistré.
2. Affichez la configuration de votre client :

   ```
   kelvaroq-cli mcp --print-config claude-desktop
   kelvaroq-cli mcp --print-config claude-code
   kelvaroq-cli mcp --print-config generic
   ```

   La rubrique Connecter une IA de la page a un bouton pour chacune : Claude Desktop, Claude Code, Autre client.
   Chaque bouton copie la configuration.
3. Collez-la dans le client. Le chemin est celui du `kelvaroq-cli.exe` qui l’a affichée. Avec
   `C:\Program Files\Kelvaroq\kelvaroq-cli.exe` :

`claude-desktop` :

```json
{
  "mcpServers": {
    "kelvaroq": {
      "args": [
        "mcp"
      ],
      "command": "C:\\Program Files\\Kelvaroq\\kelvaroq-cli.exe"
    }
  }
}
```

`claude-code` :

```
claude mcp add kelvaroq -- "C:\Program Files\Kelvaroq\kelvaroq-cli.exe" mcp
```

`generic` :

```json
{
  "args": [
    "mcp"
  ],
  "command": "C:\\Program Files\\Kelvaroq\\kelvaroq-cli.exe",
  "name": "kelvaroq",
  "transport": "stdio"
}
```

## Ce que le joueur garde

Les garde-fous sont dans le lanceur, pas dans le client d’IA. La confirmation propre au client ne compte jamais.

- Coupé par défaut. Sans Autoriser les agents IA, toute tâche et toute lecture sont refusées (`agent_disabled`) ; seul le schéma répond.
- Avant chaque tâche et chaque changement, Kelvaroq demande au joueur dans son propre dialogue : un banc, une
  préparation, un changement de réglages, une restauration des réglages, un profil enregistré, remplacé ou supprimé.
  Le dialogue montre le jeu, les réglages changés, le profil remplacé ou supprimé avec ses réglages, les parties
  et les minutes, et que le jeu prend l’écran. Refuser est le choix par défaut. Sans réponse en 120 s, c’est un refus
  (`consent_timeout`, code 7). Ce qui se fait est ce que le dialogue a montré : un profil modifié (ou apparu) après la
  question est laissé tel quel (`consent_refused`).
- Chaque opération est classée une seule fois, dans le lanceur : une lecture ne change aucune donnée du joueur (elle
  n’écrit que dans `agent\` : sa ligne de journal, la copie d’une capture), et un changement ne passe jamais par le
  chemin des lectures.
- Refus sans question : le PC est sur batterie, un programme est en plein écran, la session Windows est verrouillée, le
  processeur est occupé à plus de 15 % ailleurs, ou une variable d’instrumentation lourde est définie dans
  l’environnement.
- Bornes d’une tâche : 24 parties et 90 minutes au plus, la partie jetable et les références comprises. Le joueur peut
  baisser les deux dans la page (jusqu’à 1 partie et 10 minutes). Dans le fichier de réglages, `agentGames` et
  `agentMinutes` à 0 (jamais choisis) valent ce défaut, 24 parties et 90 minutes ; une valeur sous 10 minutes compte pour 10. Une partie dont la fin dépasserait les bornes ne
  démarre pas ; la tâche s’arrête à la borne même, la partie en cours terminée comme avec Échap.
- Pendant la tâche, un bandeau montre l’étape et les minutes restantes, et propose Arrêter. Ouvrir Kelvaroq demande s’il
  faut arrêter la tâche (Arrêter et ouvrir, Laisser finir). Un jeu lancé depuis Steam arrête la tâche
  (`player_wants_to_play`).
- Chaque commande d’agent est écrite dans `agent\audit.jsonl` : la commande, ses arguments en bref (noms d’options,
  identifiants, nombres, clés de réglages et valeurs proposées ; tout autre mot devient `<text>`), la réponse au consentement, le
  code de sortie, la durée. La page l’affiche sous Journal.

Deux risques restent.

- Un agent qui contrôle le bureau (un agent d’usage de l’ordinateur, par exemple) peut cliquer lui-même le dialogue de
  consentement. Le dialogue protège contre un agent qui ne parle qu’au serveur MCP, pas contre celui qui pilote aussi
  l’écran.
- Avec Montrer les captures à l’agent activé, les captures que l’IA regarde partent chez son fournisseur.

## Outils

Chaque schéma d’entrée est fermé (`additionalProperties: false`). Le serveur vérifie chaque entrée contre sa
déclaration avant tout appel : clés connues, identifiants conformes à leur motif, nombres dans leurs bornes, mots de
leur liste. Une entrée invalide renvoie un résultat d’erreur de code 2 et n’exécute rien.

Nature : lecture, écriture (change les fichiers propres de l’agent ou les réglages du jeu), tâche (lance une tâche
longue, voir plus bas). Consentement : le joueur est interrogé dans Kelvaroq.

| Outil | Ce qu’il fait | Nature | Consentement |
| --- | --- | --- | --- |
| `get_config` | Ce PC tel que le moteur en a besoin : cartes, processeur, mémoire, Windows, écrans, alimentation ; ce que le moteur a vu de chaque jeu. | lecture | non |
| `list_games` | La bibliothèque : numéro, titre, console, état des shaders. | lecture | non |
| `get_status` | Ce qui tourne et les shaders de chaque jeu, `prep_incomplete`, les écrans d’accueil passés. | lecture | non |
| `get_settings_reference` | Le catalogue des réglages : clés, valeurs, défaut, contraintes. | lecture | non |
| `get_game_settings` | Les réglages en vigueur d’un jeu, les valeurs refusées, les réglages imposés par une variable. | lecture | non |
| `validate_settings` | Vérifie des réglages contre le catalogue et ses contraintes ; n’écrit rien dans le jeu. | lecture | non |
| `profile_save` | Enregistre un profil d’agent (`agent\profiles`, à part des préréglages du joueur). | écriture | oui |
| `profile_list` | Les profils de l’agent. | lecture | non |
| `profile_delete` | Supprime un profil de l’agent, jamais un préréglage du joueur. | écriture | oui |
| `profile_apply_to_game` | Écrit un profil dans les réglages propres du jeu après une sauvegarde. | tâche | oui |
| `profile_restore_game` | Remet les réglages d’avant le profil (dernière sauvegarde). | tâche | oui |
| `prep_start` | Prépare les shaders d’un jeu (`essential` ou `complete`). | tâche | oui |
| `bench_plan` | Le plan d’un banc sans le jouer : parties, combinaisons ignorées avec leur raison, minutes. Une combinaison que les réglages de la base rendent impossible (`taa` à 0 avec DLSS ou FSR) est ignorée avec une raison qui nomme la valeur de la base et le `set` qui permet de la mesurer. | lecture | non |
| `bench_start` | Lance un banc. | tâche | oui |
| `job_status` | L’état d’une tâche, son étape, son code et sa raison, avec ses derniers événements. | lecture | non |
| `job_wait` | Attend les prochains événements d’une tâche, 50 s au plus. | lecture | non |
| `job_stop` | Arrête la tâche en cours de cette session ; son jeu se termine comme avec Échap. | écriture | non |
| `list_results` | Les résultats des bancs, du plus récent au plus ancien, avec leurs marques et `zones` (chaque zone parcourue : `zone`, `fps`, `low1`, `over100`, `worst`). Les identifiants sont `run:<yyyyMMdd-HHmmss>[-<suffixe>]`, le suffixe jusqu’à 32 lettres minuscules et chiffres (les 32 chiffres hexadécimaux d’un passage lancé depuis la fenêtre). | lecture | non |
| `get_result` | Les résultats d’un passage, les réglages appliqués, les marques, les pipelines et captures comptés. | lecture | non |
| `compare_results` | Deux passages comparés ; refusé s’ils ne sont pas comparables ; une différence seulement au-delà du bruit connu. | lecture | non |
| `get_frames` | Les temps d’image d’un passage par tranches, les saccades, les fréquences ; images paginées avec `offset` et `limit`. Chaque liste compte 500 éléments au plus par défaut (`most`, de 10 à 3000) : tranches fusionnées en tranches plus larges (`step_ms` en donne la largeur), saccades, fréquences et sonde coupées, le nombre d’éléments laissés de côté dans `truncated`. | lecture | non |
| `list_shots` | Les captures d’un passage : nom, zone, heure, point. | lecture | non |
| `get_shot` | Une capture en image. | lecture | voir Images |
| `compare_shots` | Les captures de deux passages appariées, en images. | lecture | voir Images |
| `list_sessions` | Les séances mesurées (« Mesurer ce jeu »). | lecture | non |
| `get_session` | Les chiffres d’une séance mesurée, par minute. | lecture | non |

Remarques :

- `send_preview` et `send_results` restent listés par le serveur et sont toujours refusés : tous deux renvoient une
  erreur de code 2, sans `reason_id`, avec le message « Sending results was removed in test.46: results stay on this PC. »
  (l’envoi a été retiré en test.46, les résultats restent sur ce PC).
- `profile_save` (il peut remplacer un profil), `profile_delete`, `profile_apply_to_game`, `profile_restore_game` et
  `job_stop` portent l’indication destructive. Un changement attend la
  réponse du joueur : le serveur lui laisse 150 s avant d’abandonner.
- `job_stop` déclare un `job_id` obligatoire. Le serveur exécute `stop --job` du lanceur : cette tâche seulement, et
  seulement si cette session l’a lancée. `job_status` et `job_wait` ne lisent qu’une tâche de cette session (`not_found`
  sinon).
- Le serveur ne lit ni n’écrit aucun fichier : chaque réponse vient du lanceur, les réglages passent par son entrée
  standard, les captures arrivent dans la réponse. Chaque serveur a son propre jeton de session, joint à chaque commande.

## Tâches longues

Une tâche tourne dans le lanceur, pas dans le serveur : elle continue si le client se ferme, dans ses bornes.

1. `bench_start`, `prep_start`, `profile_apply_to_game` ou `profile_restore_game` lance la commande du lanceur avec un
   identifiant de tâche (`job:<date>-<heure>-<hex>`) et attend au plus 45 s la réponse du joueur, l’effacement de la
   fenêtre et la première partie. Il rend `{job_id, state, plan, eta_s}` : `plan` donne le nombre de parties, les
   références, les combinaisons et les ignorées ; `eta_s` est la durée estimée en secondes.
2. État `asking` : le joueur n’a pas encore répondu. Le message précise qu’il est refusé après 120 s sans réponse.
   Suivez avec `job_wait`.
3. `job_wait` (`job_id`, `cursor`, `timeout_s` jusqu’à 50) rend les événements après le curseur, le curseur suivant et
   l’état. Rappelez-le avec le nouveau curseur jusqu’à ce que l’état soit `done`, `interrupted`, `failed` ou
   `refused`. Si le client donne un `progressToken`, le serveur envoie aussi des `notifications/progress` pour chaque
   événement de partie ou de progression.
4. `job_status` donne à tout moment l’état et les cinq derniers événements.
5. `job_stop` arrête la tâche de cette session en cours.
6. Un seul moteur sur la carte à la fois. Un second client qui lance une tâche pendant qu’une autre tourne reçoit le
   code 4 (`engine_running` ou `window_busy`).

Si le lanceur refuse au départ, le résultat d’erreur porte `job_id`, `code`, `reason_id` et `message`.

## Images

`get_shot` rend une capture en JPEG. Largeur : 1280 px par défaut, 1568 au plus, à partir de l’original de 1920 px.
`crop` est `[x, y, w, h]` en pixels de l’original.

`compare_shots` apparie les captures de deux passages par zone, heure et point, et rend deux paires par appel, soit 4
images au plus. `pair` est l’indice de la première paire à montrer (0 par défaut) ; rappelez avec un indice plus grand
pour les suivantes. Chaque image porte son passage, son nom, sa zone, son heure et son point.

Les deux outils ne marchent que si le joueur a activé Montrer les captures à l’agent. Sinon le résultat est le code 7,
`consent_refused`. Il en va de même pour la ressource des captures.

## Ressources et prompts

Ressources :

| URI | Contenu |
| --- | --- |
| `kelvaroq://reference/settings.md` | Chaque réglage, ses valeurs, quand il s’applique, ses contraintes. |
| `kelvaroq://reference/variables.md` | Les variables du moteur qu’un agent peut régler : aucune dans cette version. |
| `kelvaroq://reference/schema.json` | Les clés de chaque ligne JSON, les codes de sortie, les raisons, les contraintes. |
| `kelvaroq://config` | Ce PC. |
| `kelvaroq://runs` | Les résultats. |

Modèles de ressources :

| Modèle d’URI | Contenu |
| --- | --- |
| `kelvaroq://games/{n}/capabilities` | Ce que le moteur a vu d’un jeu. |
| `kelvaroq://games/{n}/settings` | Les réglages d’un jeu. |
| `kelvaroq://runs/{id}/results` | Les résultats d’un passage. |
| `kelvaroq://runs/{id}/frames.csv?offset={offset}&limit={limit}` | Les images d’un passage, pages de 5000 lignes au plus. |
| `kelvaroq://runs/{id}/shots/{name}` | Une capture, avec la permission du joueur. |
| `kelvaroq://sweeps/{id}` | Un balayage ou une matrice. |
| `kelvaroq://jobs/{id}/log` | Les événements d’une tâche (NDJSON). |

Prompts :

| Prompt | Arguments | But |
| --- | --- | --- |
| `optimize_for_fps` | `game`, `target_fps` | Trouver les réglages les plus beaux qui tiennent une cadence sur ce PC. |
| `compare_profiles` | `game`, `a`, `b` | Mesurer deux profils l’un contre l’autre, bruit mesuré. |
| `inspect_captures` | `a`, `b` | Comparer les captures de deux passages et dire ce qui change dans l’image. |

Règles que chaque prompt répète :

1. Lire `get_status` d’abord : le jeu doit être préparé (`prep_incomplete` faux) et avoir passé ses écrans d’accueil.
2. Planifier avec `bench_plan` avant `bench_start`, dans les bornes (24 parties et 90 minutes par défaut, 0 dans les
   réglages du joueur valant ce défaut, ou celles, plus basses, du joueur).
3. La première partie d’une tâche est jetable, jamais mesurée. La garder.
4. Une différence ne compte qu’au-delà du bruit mesuré par les références. `unknown` avec la raison `drift` veut dire
   que le PC a changé pendant la tâche : ne pas conclure.
5. Ne jamais déclarer un réglage sans effet avant d’avoir comparé ses captures avec `compare_shots`.
6. Le joueur est interrogé avant chaque tâche : attendre avec `job_wait`, ne jamais réessayer après un refus (code 7).

## Erreurs

Un outil en échec renvoie `isError: true` et un résultat `{code, reason_id, message}`. Le code est le code de sortie du
lanceur. Un agent lit `reason_id`, pas le message. Les vérifications propres du serveur renvoient le code 2 sans
`reason_id`.

| Code | Sens |
| --- | --- |
| 0 | terminé |
| 1 | échec |
| 2 | arguments erronés, ou profil inconnu |
| 3 | jeu, passage, capture ou profil introuvable |
| 4 | occupé : un moteur tourne, la fenêtre est occupée, le joueur est en plein écran, ou le PC est occupé ailleurs |
| 5 | interrompu : arrêté, un lancement Steam, les bornes de la tâche |
| 6 | refusé : ne peut pas tourner ici, agents coupés, non comparable |
| 7 | consentement absent ou refusé : le dialogue du joueur, ou captures non autorisées |
| 8 | quota atteint |

La liste des valeurs de `reason_id` est dans [cli.md](cli.md), section « Errors and reasons ». Les erreurs de protocole
utilisent les codes JSON-RPC : -32700 (erreur d’analyse), -32600 (requête invalide, lots), -32601 (méthode inconnue),
-32602 (outil inconnu ou paramètres invalides), -32603 (le lanceur n’a pas pu être exécuté), -32002 (ressource
introuvable), -32003 (capture refusée).

## Exemple de séance

1. `get_status` avec `game: 1` : vérifier que les shaders sont `ready`, que `prep_incomplete` est faux et que les
   écrans d’accueil sont passés. Sinon `prep_start`, puis `job_wait`.
2. `bench_plan` avec `game: 1`, `factors: {"upscaler_mode": ["quality", "performance"]}`, `set: {"upscaler": "dlss"}`.
   Lire les parties, les combinaisons ignorées et les minutes.
3. `bench_start` avec les mêmes arguments. Il rend `{job_id, state: "asking", plan, eta_s}`. Le joueur répond dans
   Kelvaroq.
4. `job_wait` avec le `job_id` et `cursor: 0`. Répéter avec le `cursor` rendu jusqu’à ce que `state` soit `done`.
5. `list_results`, puis `get_result` pour l’identifiant de la matrice, et `compare_results` pour deux passages
   comparables. Ne croire une différence qu’au-delà du bruit.
6. `list_shots`, puis `compare_shots` avec les deux identifiants de passage. Si le joueur n’a pas autorisé les
   captures, le code 7 revient : le dire et s’arrêter.
