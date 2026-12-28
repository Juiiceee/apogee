# Configuration

Apogee se configure uniquement par variables d'environnement. Une variable vide compte comme absente.

## Docker

L'image `ghcr.io/juiiceee/apogee` (amd64 et arm64) ne contient que le binaire : pas de shell, utilisateur 65532. Voir `docker-compose.yml` à la racine du repo.

- Avec un volume Docker (`apogee-data:/data`), rien à faire. Avec un dossier de la machine (`./data:/data`), il doit appartenir à l'utilisateur de l'image : `sudo chown 65532:65532 data`. On peut aussi lancer le conteneur avec son propre utilisateur (`user: "1000:1000"`).
- Le conteneur est à l'heure UTC : la date des sauvegardes et l'année utilisée pour la maturité suivent l'UTC.
- `claude_cli` n'est pas disponible dans l'image officielle : utilise l'image [apogee-claude](https://github.com/Juiiceee/apogee-claude), qui contient Claude Code.

## Général

| Variable | Défaut | Rôle |
|---|---|---|
| `APOGEE_PORT` | `8096` | Port HTTP. `PORT` est aussi accepté (anciennes installations). |
| `APOGEE_DATA_DIR` | `/data` | Dossier des données : `cave.db`, `photos/`, `backups/`. |
| `APOGEE_BASE_URL` | — | URL publique (ex. `https://cave.example.org`). Si elle commence par `https://`, le cookie de session est marqué `Secure`. |
| `APOGEE_LANG` | `fr` | Langue par défaut de l'interface et des réponses de l'IA (`fr` ou `en`). Chaque appareil peut en choisir une autre dans les réglages. |

## Authentification

| Variable | Défaut | Rôle |
|---|---|---|
| `APOGEE_AUTH` | `local` | `local` : comptes Apogee (le premier lancement demande de créer l'administrateur). `none` : aucune connexion, pour un accès déjà restreint (Tailscale, VPN). `proxy` : l'utilisateur est fourni par un proxy d'authentification (Authelia, Authentik…). |
| `APOGEE_AUTH_HEADER` | `Remote-User` | En mode `proxy`, en-tête qui contient le nom de l'utilisateur. Le proxy doit être le seul chemin vers Apogee, sinon n'importe qui peut forger cet en-tête. |

En mode `local` :
- mots de passe hachés avec argon2, 8 caractères minimum ;
- session d'un an dans un cookie `HttpOnly`, `SameSite=Lax` ; seule une empreinte du jeton est stockée en base ;
- après 5 échecs, le nom d'utilisateur est bloqué une minute ;
- l'administrateur ajoute et supprime les membres du foyer dans les réglages. Tout le monde partage la même cave.

## IA (facultative)

| Variable | Défaut | Rôle |
|---|---|---|
| `APOGEE_AI_PROVIDER` | `none` | `none`, `anthropic`, `openai_compat` ou `claude_cli`. Avec `none`, le scan d'étiquette et « Ce soir » sont masqués. C'est le type d'API, pas le nom du modèle (qui va dans `APOGEE_AI_MODEL`). |
| `APOGEE_AI_API_KEY` | — | Clé de l'API. Obligatoire pour `anthropic`, facultative pour `openai_compat` (inutile pour Ollama). |
| `APOGEE_AI_BASE_URL` | Anthropic : `https://api.anthropic.com` | Obligatoire pour `openai_compat`. |
| `APOGEE_AI_MODEL` | Anthropic : `claude-opus-5-5` | Obligatoire pour `openai_compat`. Pour le scan, le modèle doit accepter les images. |

Exemples :

```sh
# API Anthropic
APOGEE_AI_PROVIDER=anthropic
APOGEE_AI_API_KEY=sk-ant-...
APOGEE_AI_MODEL=claude-sonnet-5-5   # facultatif, moins cher que le défaut

# Ollama, en local (modèle de vision pour le scan)
APOGEE_AI_PROVIDER=openai_compat
APOGEE_AI_BASE_URL=http://localhost:11434/v1
APOGEE_AI_MODEL=qwen2.5vl

# DeepSeek
APOGEE_AI_PROVIDER=openai_compat
APOGEE_AI_BASE_URL=https://api.deepseek.com
APOGEE_AI_MODEL=deepseek-flash
APOGEE_AI_API_KEY=sk-...
```

Si la configuration de l'IA est fausse (valeur inconnue, variable manquante), Apogee démarre quand même, sans IA : l'erreur est dans les logs et dans Réglages, avec ce qu'il faut corriger.

Les photos et la liste de la cave ne partent vers le fournisseur qu'au moment où l'on clique sur « Lire l'étiquette » ou « Accorder ».

### `claude_cli` (réglage avancé)

Apogee lance le programme `claude` (Claude Code) déjà installé sur la machine, auquel l'utilisateur s'est connecté lui-même. Apogee ne demande, ne stocke et ne transmet aucun identifiant Claude. Ce mode n'est pas disponible dans l'image Docker officielle. L'image [apogee-claude](https://github.com/Juiiceee/apogee-claude) contient Claude Code et active ce mode : on s'y connecte une fois avec `docker exec -it apogee claude`, puis `/login`.

| Variable | Défaut | Rôle |
|---|---|---|
| `APOGEE_CLAUDE_BIN` | `~/.local/bin/claude` s'il existe, sinon `claude` du `PATH` | Chemin du programme `claude`. |

## Sauvegardes

Chaque jour, Apogee écrit `backups/apogee-AAAA-MM-JJ.tar` dans le dossier de données (base + photos) et garde les 7 dernières. La vérification a lieu au démarrage puis toutes les heures.

Restauration : arrêter Apogee, extraire l'archive dans le dossier de données (`tar -xf backups/apogee-….tar -C /data`), relancer.

## Santé et statistiques

- `GET /healthz` : `{"ok": true, "version": "…"}` si la base répond. Public, pour le healthcheck Docker. `version` est l'empreinte du front : une appli installée sur l'écran d'accueil se recharge d'elle-même au retour au premier plan quand elle change.
- `GET /api/stats` : statistiques de la cave. Demande une session, ou le jeton `APOGEE_STATS_TOKEN` s'il est défini.

| Variable | Défaut | Rôle |
|---|---|---|
| `APOGEE_STATS_TOKEN` | — | Jeton qui ouvre `/api/stats` (et seulement cette route), en `Authorization: Bearer <jeton>` ou `?token=<jeton>`. |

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
      url: http://apogee:8096/api/stats
      headers:
        Authorization: Bearer <APOGEE_STATS_TOKEN>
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
- un export Apogee (`/api/export`, bouton « Exporter toutes les données ») : ajouté à la cave existante, avec les bouteilles déjà bues et les règles de stock. Il ne contient ni les photos ni les comptes : pour tout garder, voir les sauvegardes.

Une ligne invalide annule tout l'import et le message donne son numéro.
