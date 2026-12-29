# Apogee — portage Rust et distribution auto-hébergée

> Fin décembre 2026, Apogee devient **Kve** : d'autres applis de cave à vin portaient déjà ce nom. Ce plan garde l'ancien.

## Contexte

Cave est une appli web de gestion de cave à vin, aujourd'hui en Python (stdlib uniquement) + SQLite, qui tourne sur un Raspberry Pi (`~/cave/`, service systemd `cave`, port 8096, photos dans `data/`). Front mobile (PWA) + version desktop. Claude est appelé uniquement sur action : scan d'étiquette et accord « Ce soir ».

Objectif : la réécrire en Rust et la publier en open source pour que n'importe qui la déploie chez lui en une commande. La version Rust s'appelle **Apogee** (repo, crate, binaire, image, variables d'environnement).

## Objectifs

- Un binaire unique (front, migrations et SQLite embarqués), image Docker multi-arch (amd64 + arm64) de moins de 20 Mo.
- Install : `docker compose up -d`, un seul volume `/data`, config par variables d'environnement.
- Fonctionne sans IA. L'IA est optionnelle, avec la clé de l'utilisateur.
- Migration sans perte de la base actuelle.

## Hors périmètre (pour l'instant)

App iOS native, SaaS hébergé, sync cloud, notifs Telegram, cotes du marché.

---

## Phase 0 — Audit du code existant (avant d'écrire du Rust)

Produire `docs/AUDIT.md` avec :
- toutes les routes HTTP (méthode, chemin, payload, réponse) ;
- le schéma SQLite exact (tables, colonnes, index), plus la gestion des photos ;
- la structure du front : fichiers statiques qui appellent une API JSON, ou HTML généré côté Python ? ;
- les prompts envoyés à Claude (scan, « Ce soir ») et le format de réponse attendu ;
- les règles locales de garde (région × couleur × millésime) ;
- le calcul des statuts de maturité (à attendre, prête, apogée, à boire vite, passée) et des stats ;
- tout ce qui est propre au Pi ou à la maison : Pi-hole, hostname `pi`, carte homepage, chemins en dur.

**Critère :** l'audit suffit à réimplémenter l'appli sans relire le Python.

## Phase 1 — Portage 1:1

But : remplacer le Python sur le Pi sans que le front ni les données bougent.

- Workspace cargo : crate unique `apogee` (binaire). Découper en modules : `api`, `db`, `domain` (maturité, garde, stats), `ai`, `photos`, `config`.
- Stack : `axum` + `tokio`, `rusqlite` (feature `bundled`) ou `sqlx` sqlite, `serde`, `reqwest` (rustls, pas d'OpenSSL), `rust-embed` pour le front, `image` pour redimensionner les photos avant l'envoi à l'IA, `tracing`.
- Mêmes routes, mêmes JSON, même schéma. Le front existant est embarqué tel quel.
- Les comportements marqués ⚠ dans `docs/AUDIT.md` sont reproduits tels quels ; les corrections attendent la phase 2.
- IA : on garde l'appel au CLI Claude Code (`claude -p`), comme le Python. Pas d'appel direct à l'API dans cette phase.
- Migrations versionnées (`PRAGMA user_version` ou `refinery`), la v1 = le schéma actuel. Ouvrir une base existante ne doit rien casser.
- La logique métier (maturité, garde, stats, échange de places, rangement auto) est dans `domain` en fonctions pures, avec des tests unitaires qui reprennent les cas du Python.
- Tests d'intégration sur l'API, avec une base de test et un client IA mocké.

**Critères :**
- `cargo test` est vert, `cargo clippy -- -D warnings` est propre ;
- copie de `~/cave/data/` → le binaire Rust sert exactement la même cave ;
- remplacement du service systemd sur le Pi, avec 48 h d'usage réel sans régression.

**État : fait** (PR #3). Différentiel avec le Python sur une copie des vraies données : réponses et base identiques. Déployé sur le Pi (`apogee.service`, copie des données dans `~/apogee/data`) ; scan et accord réels validés depuis le téléphone. Les 48 h ont été raccourcies par décision : tous les parcours avaient été utilisés en vrai.

## Phase 2 — Généralisation (rendre l'appli utilisable par d'autres)

1. **Config** par variables d'environnement, avec des valeurs par défaut raisonnables :
   `APOGEE_DATA_DIR=/data`, `APOGEE_PORT=8096`, `APOGEE_BASE_URL`, `APOGEE_AI_PROVIDER` (`none`|`anthropic`|`openai_compat`|`claude_cli`), `APOGEE_AI_API_KEY`, `APOGEE_AI_BASE_URL`, `APOGEE_AI_MODEL`, `APOGEE_LANG`.
2. **Auth** : comptes locaux (hash argon2), session par cookie HttpOnly. Premier lancement = écran de création du compte admin. Plusieurs utilisateurs pour un même foyer, sur une seule cave partagée. Option `APOGEE_AUTH=none` pour ceux qui sont derrière Tailscale ou un proxy d'auth (Authelia, Authentik), via un header de confiance.
3. **IA abstraite** : trait `AiProvider` avec `scan_label(image) -> WineDraft` et `pair(dish, candidates) -> Vec<Suggestion>`. Implémentations Anthropic et compatible OpenAI (ce qui couvre Ollama et les modèles locaux). Avec `none`, les boutons IA sont masqués et la saisie manuelle utilise les règles locales de garde.
   - `claude_cli` (réglage avancé) : appelle le binaire `claude` (Claude Code) déjà installé sur l'hôte, auquel l'utilisateur s'est connecté lui-même avec son abonnement. Apogee ne demande, ne stocke et ne transmet jamais d'identifiant ou de token Claude (règles d'Anthropic : pas de login claude.ai proposé par une appli tierce). Absent de l'image Docker, documenté sobrement et pas mis en avant dans le README. Pour ceux qui n'ont pas de clé API, l'alternative recommandée est Ollama.
4. **Import** : CSV CellarTracker, export Vivino, CSV/Excel générique avec mapping de colonnes. Plus l'import JSON de l'export natif existant.
5. **Sauvegardes** : dump SQLite + photos (tar) quotidien dans `/data/backups`, rotation sur 7 jours.
6. **i18n** FR/EN (fichiers de traduction côté front, langue choisie dans les réglages).
7. **Nettoyage** : supprimer tout ce qui est propre au Pi ou à la maison. La carte homepage devient `GET /api/stats` (JSON stable, documenté pour le widget `customapi` de gethomepage).
8. **Santé** : `GET /healthz` pour le healthcheck Docker.

**Critères :** une installation neuve sans clé IA est utilisable de bout en bout ; une installation avec Ollama scanne une étiquette.

**État : fait** (branche `phase-2-generalize`). Variables et formats documentés dans `docs/CONFIG.md`. Écarts par rapport au plan :
- le trait `AiProvider` expose une seule méthode `complete(prompt, image)` ; les prompts et le contrôle des réponses restent communs à tous les fournisseurs ;
- le scan avec un fournisseur compatible OpenAI a été validé en réel avec DeepSeek (`deepseek-flash`), même format qu'Ollama ; un essai avec Ollama reste à faire ;
- pas de lecture directe des fichiers Excel (`.xlsx`) : il faut passer par un CSV, pour ne pas alourdir le binaire ;
- `/api/summary` est remplacé par `/api/stats`, qui suit les règles de maturité de l'interface ; jeton facultatif `APOGEE_STATS_TOKEN` pour le widget homepage ;
- en plus : `APOGEE_AUTH=proxy` (en-tête de confiance), `APOGEE_CLAUDE_BIN`, migrations v2 (comptes, sessions) et v3 (`garde_source = 'ai'`).

## Phase 3 — Packaging et CI

- Dockerfile multi-stage : build avec `cargo-zigbuild` (musl), image finale `scratch` ou `distroless/static`, utilisateur non-root.
- GitHub Actions : tests + clippy sur PR ; sur un tag `v*`, images `linux/amd64` et `linux/arm64` vers `ghcr.io/juiiceee/apogee` et binaires attachés à la release.
- `docker-compose.yml` d'exemple (volume `./data:/data`, variables commentées).
- Exemples de reverse proxy (Caddy, Traefik) dans `docs/`.
- Licence : AGPL-3.0.

**Critère :** sur une machine vierge, `docker compose up -d` donne l'appli fonctionnelle en moins de 2 minutes.

**État : fait** (PR #5). Version `v0.1.0` publiée le 2026-12-16 : image publique `ghcr.io/juiiceee/apogee` (amd64, arm64) et binaires statiques dans la release GitHub. Vérifié sans compte Docker ni image en cache : `docker compose up -d` donne l'appli en bonne santé en quelques secondes.
- Image `scratch` d'environ 3 Mo compressée (binaire statique musl, certificats racine, utilisateur 65532), healthcheck par `apogee healthcheck`, arrêt propre sur SIGTERM.
- Testé en local : `docker compose up -d` depuis un dossier vide, l'appli répond en 1 s ; appel HTTPS à une IA depuis le conteneur ; binaires amd64 et arm64 statiques.
- Exemples de proxy dans `docs/REVERSE_PROXY.md` (Caddy, Traefik, nginx, auth par proxy).
- Le dépôt et l'image sur ghcr.io sont publics. Versions suivantes : `v0.1.1` et `v0.1.2` (2026-12-17).

## Phase 4 — Lancement

- README en anglais : une phrase de pitch, captures (plan de cave avec les anneaux de maturité, fiche vin, « Ce soir »), installation en 3 lignes, tableau des variables d'environnement, FAQ (IA optionnelle, confidentialité).
- Démo publique en lecture seule, avec une cave fictive (optionnel).
- Post sur r/selfhosted, puis templates Umbrel, CasaOS, YunoHost et Unraid si l'accueil est bon.

**État : en cours.**
- README en anglais fait (#13), puis vitrine : badges, captures en anglais, carte de partage (#42).
- Logo : la lune à la place du « o » (#44), reprise dans l'appli (#45). Fichiers dans `docs/logo/`.
- Image Docker avec Claude Code : dépôt `Juiiceee/apogee-claude`.
- Reste : démo publique (optionnelle), post sur r/selfhosted, templates.

---

## Règles pour l'implémentation

- Une phase par branche et par PR, sans passer à la suivante avant que les critères de la phase soient remplis.
- Jamais de clé API ni de donnée perso dans le repo, les logs ou les tests.
- Pas de `unwrap()` hors tests. Erreurs typées (`thiserror`) et réponses API cohérentes.
- Ne jamais toucher à `~/cave/data/` sur le Pi : travailler sur une copie.
- Garder le binaire léger : pas de dépendance lourde sans justification.
