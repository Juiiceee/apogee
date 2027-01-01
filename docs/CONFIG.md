# Configuration

Kve se configure uniquement par variables d'environnement. Une variable vide compte comme absente. Les anciens noms en `APOGEE_…` (Kve s'appelait Apogee jusqu'à la 0.4) marchent toujours ; si les deux existent, `KVE_…` l'emporte.

## Docker

L'image `ghcr.io/juiiceee/kve` (amd64 et arm64) ne contient que le binaire : pas de shell, utilisateur 65532. Voir `docker-compose.yml` à la racine du repo.

- Avec un volume Docker (`kve-data:/data`), rien à faire. Avec un dossier de la machine (`./data:/data`), il doit appartenir à l'utilisateur de l'image : `sudo chown 65532:65532 data`. On peut aussi lancer le conteneur avec son propre utilisateur (`user: "1000:1000"`).
- Le conteneur est à l'heure UTC : la date des sauvegardes et l'année utilisée pour la maturité suivent l'UTC.
- `claude_cli` n'est pas disponible dans l'image officielle : utilise l'image [kve-claude](https://github.com/Juiiceee/kve-claude), qui contient Claude Code.

## Général

| Variable | Défaut | Rôle |
|---|---|---|
| `KVE_PORT` | `8096` | Port HTTP. `PORT` est aussi accepté (anciennes installations). |
| `KVE_DATA_DIR` | `/data` | Dossier des données : `cave.db`, `photos/`, `backups/`. |
| `KVE_BASE_URL` | — | URL publique (ex. `https://cave.example.org`). Si elle commence par `https://`, le cookie de session est marqué `Secure`. Nécessaire avec `KVE_AUTH=none` si tu ouvres Kve par un nom de domaine à toi. |
| `KVE_LANG` | `fr` | Langue par défaut de l'interface et des réponses de l'IA (`fr` ou `en`). Chaque appareil peut en choisir une autre dans les réglages. |

## Authentification

| Variable | Défaut | Rôle |
|---|---|---|
| `KVE_AUTH` | `local` | `local` : comptes Kve (le premier lancement demande de créer l'administrateur). `none` : aucune connexion, pour un accès déjà restreint (Tailscale, VPN) ; Kve ne répond alors que sur une adresse IP, un nom local (`nas`, `nas.local`, `*.ts.net`…) ou le nom de `KVE_BASE_URL`, pour qu'un site web ne puisse pas se faire passer pour lui. `proxy` : l'utilisateur est fourni par un proxy d'authentification (Authelia, Authentik…). |
| `KVE_AUTH_HEADER` | `Remote-User` | En mode `proxy`, en-tête qui contient le nom de l'utilisateur. Le proxy doit être le seul chemin vers Kve, sinon n'importe qui peut forger cet en-tête. |

En mode `local` :
- mots de passe hachés avec argon2, 8 caractères minimum ;
- session d'un an dans un cookie `HttpOnly`, `SameSite=Lax` ; seule une empreinte du jeton est stockée en base ;
- après 5 échecs, le nom d'utilisateur est bloqué une minute (de même pour le changement de mot de passe) ;
- l'administrateur ajoute et supprime les membres du foyer dans les réglages. Tout le monde partage la même cave.

## IA (facultative)

Le plus simple : **Réglages → IA**, sans redémarrer. Avec les comptes Kve, c'est réservé à l'administrateur ; avec `KVE_AUTH=none` ou `proxy`, toute personne qui ouvre Kve peut le faire. La clé est gardée dans `ai.json`, dans le dossier de données (droits `0600`), hors des sauvegardes et de l'export.

Les variables ci-dessous gardent la main : dès que `KVE_AI_PROVIDER` est définie, l'IA ne se change plus dans les Réglages.

| Variable | Défaut | Rôle |
|---|---|---|
| `KVE_AI_PROVIDER` | choix fait dans les Réglages | `none`, `anthropic`, `openai_compat` ou `claude_cli`. Avec `none`, le scan d'étiquette et « Ce soir » sont masqués. C'est le type d'API, pas le nom du modèle (qui va dans `KVE_AI_MODEL`). |
| `KVE_AI_API_KEY` | — | Clé de l'API. Obligatoire pour `anthropic`, facultative pour `openai_compat` (inutile pour Ollama). |
| `KVE_AI_BASE_URL` | Anthropic : `https://api.anthropic.com` | Obligatoire pour `openai_compat`. |
| `KVE_AI_MODEL` | Anthropic : `claude-opus-5-5` | Obligatoire pour `openai_compat`. Pour le scan, le modèle doit accepter les images. |

Exemples :

```sh
# API Anthropic
KVE_AI_PROVIDER=anthropic
KVE_AI_API_KEY=sk-ant-...
KVE_AI_MODEL=claude-sonnet-5-5   # facultatif, moins cher que le défaut

# Ollama, en local (modèle de vision pour le scan)
KVE_AI_PROVIDER=openai_compat
KVE_AI_BASE_URL=http://localhost:11434/v1
KVE_AI_MODEL=qwen2.5vl

# DeepSeek
KVE_AI_PROVIDER=openai_compat
KVE_AI_BASE_URL=https://api.deepseek.com
KVE_AI_MODEL=deepseek-flash
KVE_AI_API_KEY=sk-...
```

Si la configuration de l'IA est fausse (valeur inconnue, variable manquante), Kve démarre quand même, sans IA : l'erreur est dans les logs et dans Réglages, avec ce qu'il faut corriger.

Les photos et la liste de la cave ne partent vers le fournisseur qu'au moment où l'on clique sur « Lire l'étiquette » ou « Accorder ».

### `claude_cli` (réglage avancé)

Kve lance le programme `claude` (Claude Code) déjà installé sur la machine, auquel l'utilisateur s'est connecté lui-même. Kve ne demande, ne stocke et ne transmet aucun identifiant Claude. Ce mode n'est pas disponible dans l'image Docker officielle. L'image [kve-claude](https://github.com/Juiiceee/kve-claude) contient Claude Code et active ce mode : on s'y connecte une fois avec `docker exec -it kve claude`, puis `/login`.

| Variable | Défaut | Rôle |
|---|---|---|
| `KVE_CLAUDE_BIN` | `~/.local/bin/claude` s'il existe, sinon `claude` du `PATH` | Chemin du programme `claude`. Si elle est définie et que rien d'autre n'est choisi, Kve utilise `claude_cli`. |

## Sauvegardes

Chaque jour, Kve écrit `backups/kve-AAAA-MM-JJ.tar` dans le dossier de données (base + photos) et garde les 7 dernières. Seul le compte qui lance Kve (ou root) peut lire ce dossier et la base. La vérification a lieu au démarrage puis toutes les heures.

Restauration : arrêter Kve, extraire l'archive dans le dossier de données (`tar -xf backups/kve-….tar -C /data`), relancer.

## Santé et statistiques

- `GET /healthz` : `{"ok": true, "version": "…"}` si la base répond. Public, pour le healthcheck Docker. `version` est l'empreinte du front : une appli installée sur l'écran d'accueil se recharge d'elle-même au retour au premier plan quand elle change.
- `GET /api/stats` : statistiques de la cave. Demande une session, ou le jeton `KVE_STATS_TOKEN` s'il est défini.

| Variable | Défaut | Rôle |
|---|---|---|
| `KVE_STATS_TOKEN` | — | Jeton qui ouvre `/api/stats` (et seulement cette route), en `Authorization: Bearer <jeton>` ou `?token=<jeton>`. |

Réponse de `/api/stats` (format stable) :

```json
{
  "bottles": 24,
  "wines": 11,
  "ready": 15,
  "drink_soon": 3,
  "drink_soon_names": ["Domaine X Cuvée Y 2018"],
  "value": 640,
  "maturity": {"wait": 6, "ready": 9, "peak": 3, "soon": 2, "past": 1, "unknown": 3},
  "by_color": {"red": 16, "white": 5, "rose": 0, "sparkling": 3, "sweet": 0, "fortified": 0}
}
```

- `ready` : bouteilles prêtes, à leur apogée ou à boire vite. `drink_soon` : à boire vite ou fenêtre dépassée. Mêmes règles que l'interface.
- `value` : somme des prix d'achat des bouteilles en cave, arrondie.

Widget `customapi` de [gethomepage](https://gethomepage.dev) :

```yaml
- Cave:
    icon: mdi-glass-wine
    href: https://cave.example.org
    widget:
      type: customapi
      url: http://kve:8096/api/stats
      headers:
        Authorization: Bearer <KVE_STATS_TOKEN>
      mappings:
        - field: bottles
          label: Bouteilles
        - field: ready
          label: Prêtes
        - field: drink_soon
          label: À boire vite
```

## Import

Réglages → « Importer » accepte :
- un CSV (séparateur `,`, `;` ou tabulation) : les colonnes de CellarTracker et de Vivino sont reconnues, les autres s'associent à la main. Pour un fichier Excel, l'enregistrer d'abord en CSV ; l'export Vivino est un `.zip` à décompresser ;
- un export Kve (`/api/export`, bouton « Exporter toutes les données ») : ajouté à la cave existante, avec les bouteilles déjà bues et les règles de stock. Il ne contient ni les photos ni les comptes : pour tout garder, voir les sauvegardes.

Une ligne invalide annule tout l'import et le message donne son numéro.
