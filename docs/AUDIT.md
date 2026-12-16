# Audit de Cave (version Python) — Phase 0

Source auditée : `~/cave/` sur le Pi, version du 2026-12-14 (`app.py` 411 lignes, `static/app.js` 690 lignes, `static/app.css` 386 lignes, `static/index.html`, manifest et icônes).
Objectif : pouvoir réimplémenter l'appli sans relire le Python. Les comportements bizarres sont signalés **⚠** : la phase 1 les reproduit tels quels (portage 1:1), sauf décision contraire.

---

## 1. Architecture générale

- **Backend** : `app.py`, Python 3 stdlib uniquement (`http.server.ThreadingHTTPServer` + `sqlite3`). Un thread par requête, une nouvelle connexion SQLite par requête (`with db() as con` = transaction commit/rollback ; la connexion n'est jamais fermée explicitement).
- **Front** : SPA vanilla JS, **fichiers statiques** qui appellent une API JSON. Aucun HTML n'est généré côté Python. Tout le rendu (HTML par template strings) est fait dans `app.js`.
- **Routage front** : par hash (`#/`, `#/cave`, `#/vins`, `#/vin/<id>`, `#/carnet`, `#/reglages`).
- **Modèle de données côté front** : au chargement et après chaque écriture, le front recharge **tout** via `GET /api/state` et recalcule tout localement (maturité, stats, filtres, tris).
- **Logique métier côté client** : maturité, règles de garde, stats de l'accueil et du carnet sont **dans `app.js`**, pas dans le Python. Le serveur ne calcule que `/api/summary` (avec une définition de « prête » différente, voir §6.4).
- **IA** : le serveur lance le **CLI Claude Code** (`~/.local/bin/claude -p ...`) en sous-processus. Pas d'appel HTTP direct à l'API.
- Écoute sur `0.0.0.0:$PORT` (défaut 8096). Pas d'auth, pas de TLS, pas de logs (`log_message` neutralisé).
- Dates/heures : heure locale du serveur (Pi en `Europe/Paris`), ISO sans fuseau.

## 2. Arborescence et fichiers

```
~/cave/
  app.py
  static/  index.html  app.js  app.css  manifest.webmanifest  icon.svg  icon-180.png  icon-512.png
  data/    cave.db     photos/<32 hex>.jpg
```

Chemins calculés depuis l'emplacement de `app.py` (`ROOT/data`, `ROOT/static`). `init()` au démarrage : crée `data/photos/`, exécute le schéma (`CREATE TABLE IF NOT EXISTS`), et insère une zone par défaut **si la table `zones` est vide** : `('Casier', 'grid', 4, 6, 0)`.

⚠ Supprimer toutes les zones puis redémarrer recrée « Casier ».

---

## 3. Schéma SQLite exact

`PRAGMA user_version` = **0**. **Aucun index** (hors clés primaires). `journal_mode` = `delete` (défaut). `PRAGMA foreign_keys = ON` à chaque connexion (nécessaire pour les `ON DELETE`).

```sql
CREATE TABLE zones (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL DEFAULT 'grid',
  rows INTEGER NOT NULL, cols INTEGER NOT NULL, sort INTEGER NOT NULL DEFAULT 0);
CREATE TABLE wines (
  id INTEGER PRIMARY KEY, name TEXT, producer TEXT, appellation TEXT, region TEXT, country TEXT,
  color TEXT NOT NULL DEFAULT 'red', vintage INTEGER, grapes TEXT, size_ml INTEGER DEFAULT 750,
  price REAL, purchased_at TEXT, purchased_from TEXT,
  drink_from INTEGER, drink_peak INTEGER, drink_until INTEGER, garde_source TEXT DEFAULT 'auto',
  notes TEXT, photo TEXT, created_at TEXT NOT NULL);
CREATE TABLE bottles (
  id INTEGER PRIMARY KEY, wine_id INTEGER NOT NULL REFERENCES wines(id) ON DELETE CASCADE,
  zone_id INTEGER REFERENCES zones(id) ON DELETE SET NULL, row INTEGER, col INTEGER,
  status TEXT NOT NULL DEFAULT 'in', added_at TEXT NOT NULL, removed_at TEXT);
CREATE TABLE tastings (
  id INTEGER PRIMARY KEY, wine_id INTEGER NOT NULL REFERENCES wines(id) ON DELETE CASCADE,
  bottle_id INTEGER, date TEXT NOT NULL, rating REAL, notes TEXT, occasion TEXT, food TEXT);
```

### Domaines de valeurs

| Colonne | Valeurs | Notes |
|---|---|---|
| `zones.kind` | `grid` (casier) \| `shelves` (clayettes) | Non validé côté serveur. Influence seulement l'affichage. |
| `zones.rows`, `cols` | 1..30 | Clamp serveur. Pour `shelves` : rows = clayettes, cols = bouteilles par clayette. |
| `zones.sort` | entier | Ordre d'affichage (`ORDER BY sort, id`). |
| `wines.color` | `red` `white` `rose` `sparkling` `sweet` `fortified` | Valeur inconnue → `red` (à l'écriture). |
| `wines.garde_source` | `auto` (règle locale) \| `manual` (saisie) \| `claude` | Non validé côté serveur. |
| `wines.vintage` | entier ou NULL | NULL = non millésimé (« NM »). |
| `wines.size_ml` | 375, 500, 750, 1500, 3000 (proposés par le front) | Pas de contrainte serveur. |
| `wines.price` | REAL, € par bouteille | |
| `wines.purchased_at` | `YYYY-MM-DD` (input date) | Texte libre côté serveur. |
| `wines.photo` | `^[0-9a-f]{32}\.jpg$` ou NULL | Validé ; sinon forcé à NULL. |
| `wines.created_at`, `bottles.added_at` | `YYYY-MM-DDTHH:MM:SS` heure locale | `datetime.now().isoformat(timespec="seconds")`. |
| `bottles.status` | `in` \| `drunk` \| `gifted` | |
| `bottles.row`, `col` | **0-based**, NULL si « à ranger » | (`zone_id`, `row`, `col`) tous NULL ensemble. |
| `bottles.removed_at` | `YYYY-MM-DD` | Date de sortie (bue/offerte). |
| `tastings.rating` | REAL, 0..20 par pas de 0,5 (slider front) | NULL possible. |
| `tastings.date` | `YYYY-MM-DD` | |
| `tastings.bottle_id` | id de bouteille, **sans FK** | |

### Invariants implicites (non garantis par le schéma)

- Une place (`zone_id`, `row`, `col`) contient au plus une bouteille `status='in'`. **Aucune contrainte UNIQUE** : c'est le code qui l'assure.
- Une bouteille sortie (`drunk`/`gifted`) a `zone_id/row/col = NULL`.
- Suppression d'un vin → cascade sur `bottles` et `tastings`. Suppression d'une zone → le code remet d'abord ses bouteilles à NULL (le `SET NULL` du FK ferait pareil pour `zone_id` mais laisserait `row/col`).

### Migration v1 (Phase 1)

La v1 Rust = ce schéma exact. Base existante : `user_version = 0` et tables présentes → la marquer v1 sans rien modifier. Base vide → créer le schéma + zone par défaut, puis `user_version = 1`.

---

## 4. Photos

- **Upload** : `POST /api/photo` avec `{"data": "<data URL ou base64>"}`. Le serveur coupe tout ce qui précède la première virgule, décode le base64, vérifie que les octets commencent par `FF D8` (JPEG), écrit `data/photos/<uuid4 hex>.jpg`, répond `{"photo": "<nom>"}`.
- **Pas de traitement serveur** (ni redimensionnement, ni EXIF). Le **front redimensionne** avant envoi : plus grand côté ≤ 1400 px, canvas → `image/jpeg` qualité 0,85 (`shrink()` dans `app.js`). L'EXIF est donc perdu, et l'orientation est celle qu'applique le navigateur.
- **Taille max** d'une requête : 12 000 000 octets de corps (sinon 400 « requête trop grosse »).
- **Service** : `GET /photos/<32 hex>.jpg`, `Content-Type: image/jpeg`, `Cache-Control: public, max-age=31536000`.
- Le lien vin → photo est `wines.photo` (une seule photo par vin).
- ⚠ **Aucun nettoyage** : les photos ne sont jamais supprimées (vin supprimé, photo remplacée, scan abandonné). Une photo orpheline existe déjà dans la base réelle.

---

## 5. API HTTP

Format commun :
- Réponses JSON `application/json; charset=utf-8`, `Cache-Control: no-store`, `ensure_ascii=False` (UTF-8 brut).
- Corps de requête : JSON (lu pour POST/PUT ; **ignoré pour DELETE**). Corps vide → `{}`.
- Les ids de chemin sont `\d+`. Les routes sont matchées en entier (`re.fullmatch`) sur le chemin sans query string.
- Écriture réussie → `{"ok": true}` (sauf mention contraire).

### Erreurs

| Cause | Code | Corps |
|---|---|---|
| Route inconnue, ou ressource absente quand le code renvoie `None` | 404 | `{"error": "introuvable"}` |
| `ValueError`, `KeyError`, `TypeError`, `sqlite3.IntegrityError` (JSON invalide, champ manquant, conversion impossible, FK…) | 400 | `{"error": str(e)}` ⚠ pour un `KeyError` le message est le nom de la clé entre quotes, ex. `"'name'"` |
| `RuntimeError` (IA occupée, CLI en erreur, réponse illisible) | 503 | `{"error": "..."}` |
| Timeout du CLI Claude (150 s) | 504 | `{"error": "Claude a mis trop de temps à répondre."}` |
| Toute autre exception | — | ⚠ non rattrapée : connexion fermée sans réponse |

Méthodes non gérées (HEAD, PATCH…) : 501 par défaut de `http.server`. Le front affiche `data.error` dans un toast.

### 5.1 Lecture

#### `GET /api/state`
Tout l'état, rechargé par le front après chaque action. C'est aussi l'**export JSON** (lien « Exporter toutes les données » dans Réglages, `download="cave-export.json"`).
```jsonc
{
  "zones":    [ /* toutes les colonnes de zones, ORDER BY sort, id */ ],
  "wines":    [ /* toutes les colonnes de wines + 3 champs calculés, ORDER BY created_at DESC */
                { "...": "...", "in_cellar": 2,      // nb bouteilles status='in'
                                "drunk": 1,          // nb bouteilles status!='in' (bues + offertes)
                                "avg_rating": 16.5 } // ROUND(AVG(tastings.rating), 1) ou null
              ],
  "bottles":  [ /* bouteilles status='in' uniquement, ORDER BY id */ ],
  "tastings": [ /* toutes, ORDER BY date DESC, id DESC */ ],
  "year": 2026  // année courante du serveur, utilisée par le front pour la maturité
}
```

#### `GET /api/summary`
Pour la carte homepage (et prévu pour Telegram). Calcul en §6.4.
```json
{"bottles": 11, "ready": 7, "drink_soon": 2, "value": 340, "drink_soon_names": ["Domaine X Cuvée Y 2019"]}
```

#### Statique
| Chemin | Fichier | Content-Type | Cache |
|---|---|---|---|
| `/`, `/index.html` | `static/index.html` | `text/html; charset=utf-8` | `no-cache` |
| `/<nom>.(css\|js\|svg\|png\|webmanifest)` (nom `[\w.-]+`, un seul niveau) | `static/<nom>` | `text/css`, `application/javascript`, `image/svg+xml`, `image/png`, `application/manifest+json`, **toujours suffixé `; charset=utf-8`** (⚠ même pour le PNG) | `no-cache` |
| `/photos/<32hex>.jpg` | `data/photos/...` | `image/jpeg` | `public, max-age=31536000` |

Fichier absent → 404 JSON. Tout autre GET → 404 JSON. Pas de fallback SPA nécessaire (routage par hash).

### 5.2 Vins

#### `POST /api/wines` — créer un vin et ses bouteilles
Corps : champs vin (voir *normalisation*) + `quantity` (défaut 1) + `auto_place` (défaut `true`).
- `created_at = now()`. Insert avec uniquement les champs présents dans le corps.
- Puis `add_bottles(wine_id, quantity, auto_place)` (§6.5).
- Réponse : `{"id": <wine_id>}`.

**Normalisation des champs vin (`clean_wine`)**, utilisée pour POST et PUT. Champs acceptés : `name producer appellation region country color vintage grapes size_ml price purchased_at purchased_from drink_from drink_peak drink_until garde_source notes photo`. Les autres clés sont ignorées. Pour chaque champ **présent** :
1. chaîne → `strip()`, chaîne vide → `null` ;
2. `vintage size_ml drink_from drink_peak drink_until` non null → `int(float(v))` (ex. `"2019"`, `"2019.7"` → 2019 ; non numérique → 400) ;
3. `price` non null → `float(str(v).replace(",", "."))` ;
4. `color` hors liste (y compris `null`) → `"red"` ;
5. `photo` ne matchant pas `^[0-9a-f]{32}\.jpg$` → `null` (le fichier n'a pas besoin d'exister).

Pas de champ obligatoire côté serveur (le front exige au moins domaine, cuvée ou appellation).

#### `PUT /api/wines/{id}`
Corps : champs vin partiels. `UPDATE` des seuls champs présents (après normalisation). Corps sans champ valide → rien. Id inexistant → `{"ok": true}` quand même.

#### `DELETE /api/wines/{id}`
Supprime le vin (cascade bouteilles + dégustations). La photo reste sur disque. Toujours `{"ok": true}`.

#### `POST /api/wines/{id}/bottles`
Corps : `{"quantity": n, "auto_place": bool}` (défauts 1 et `true`). Voir §6.5. Id inexistant → 400 (IntegrityError FK).

### 5.3 Bouteilles

#### `POST /api/bottles/{id}/move`
Corps : `{"zone_id": int|null, "row": int, "col": int}` (0-based). Voir §6.6. Bouteille absente ou pas `in` → 404. Place hors grille ou zone absente → 400 « emplacement invalide ».

#### `POST /api/bottles/{id}/drink`
Corps : `{"gifted": bool, "date": "YYYY-MM-DD", "rating": num|str|null, "notes", "occasion", "food"}`.
- Bouteille absente ou pas `in` → 404.
- `status = "gifted"` si `gifted` est truthy, sinon `"drunk"` ; `removed_at = date` ou la date du jour ; place → NULL.
- Si `drunk` : insert dans `tastings` (`wine_id`, `bottle_id`, `date`, `rating` = `float(rating)` ou NULL si `null`/`""`, `notes`, `occasion`, `food` tels quels, chaînes vides incluses).
- Si `gifted` : pas de dégustation.

#### `DELETE /api/bottles/{id}`
Suppression brute de la ligne. **Non utilisé par le front.**

#### `POST /api/bottles/autoplace`
Corps : `{"zone_id": int?}`. Range toutes les bouteilles `in` sans place (par id croissant) dans les places libres (§6.5), éventuellement limitées à une zone. S'arrête quand l'un des deux est épuisé.

### 5.4 Dégustations

Ces deux routes ne sont **pas utilisées par le front** (pas d'édition des dégustations dans l'UI).

#### `PUT /api/tastings/{id}`
Corps : `date rating notes occasion food`. ⚠ Remplace les **5** colonnes : une clé absente → NULL. `date` absente → 400 (NOT NULL). `rating` stocké tel quel (pas de conversion).

#### `DELETE /api/tastings/{id}`
Supprime la ligne.

### 5.5 Zones

#### `POST /api/zones`
Corps : `{"name", "kind"?, "rows", "cols", "sort"?}`.
- `name.strip()` ou `"Zone"` si vide ; `name` absent → 400.
- `kind` défaut `grid`, non validé.
- `rows`/`cols` : `int()` puis clamp 1..30 ; absents → 400.
- `sort` : `int(sort or 99)` ⚠ un `sort` à 0 devient 99.
- Le front envoie toujours `{"name": "Cave électrique", "kind": "shelves", "rows": 8, "cols": 12}`.

#### `PUT /api/zones/{id}`
Corps : `{"name", "kind"?, "rows", "cols"}`. Mêmes règles (sans `sort`). **D'abord**, les bouteilles de cette zone avec `row >= rows` ou `col >= cols` passent « à ranger » (NULL). Puis update.

#### `DELETE /api/zones/{id}`
Ses bouteilles passent « à ranger », puis la zone est supprimée.

### 5.6 IA (sur action uniquement)

#### `POST /api/ai/label`
Corps : `{"photo": "<32hex>.jpg"}`. Nom invalide ou fichier absent → 400 « photo inconnue ». Réponse : objet JSON renvoyé par Claude (§7.2), `color` remise à `null` si hors liste.

#### `POST /api/ai/pairing`
Corps : `{"dish": "..."}`. `dish` trimé et tronqué à 200 caractères ; vide → 400 « plat vide ». Cave sans bouteille `in` → 400 « la cave est vide ». Réponse : `{"picks": [{"wine_id", "why"}], "tip"}` (§7.3).

### 5.7 Appels faits par le front

| Écran / action | Appel |
|---|---|
| Chargement, après chaque écriture | `GET /api/state` |
| Photo prise ou importée | `POST /api/photo` |
| « ✨ Lire l'étiquette » (automatique en mode scan) | `POST /api/ai/label` |
| « Ce soir » → Accorder | `POST /api/ai/pairing` |
| Formulaire vin (création) | `POST /api/wines` puis, si une place a été choisie dans le plan : `GET /api/state`, `POST /api/bottles/{1re}/move`, et si plusieurs bouteilles `POST /api/bottles/autoplace` |
| Formulaire vin (édition) | `PUT /api/wines/{id}` |
| Supprimer le vin | `DELETE /api/wines/{id}` |
| Ajouter des bouteilles (stepper 1..48) | `POST /api/wines/{id}/bottles` |
| Déplacer / échanger / retirer de sa place | `POST /api/bottles/{id}/move` |
| Ouvrir une bouteille | `POST /api/bottles/{id}/drink` |
| « Ranger automatiquement » | `POST /api/bottles/autoplace` avec `{}` |
| Réglages : ajouter / enregistrer / supprimer une zone | `POST /api/zones`, `PUT /api/zones/{id}`, `DELETE /api/zones/{id}` |
| Export | lien vers `GET /api/state` |

⚠ Création avec place choisie : l'`autoplace` final range **toutes** les bouteilles « à ranger » de la cave, pas seulement celles du nouveau vin.

---

## 6. Règles métier

### 6.1 Maturité (front, `maturity(w, year)`)

Entrée : `drink_from` (f), `drink_peak` (p, facultatif), `drink_until` (u), `year` = `S.year` (**année serveur** de `/api/state`, pas le mois). Évaluation dans cet ordre, la première qui s'applique gagne :

```
si f ou u absent (null/0)                       → unknown  « Garde inconnue » / « ? »
si year < f                                      → wait     « Patience » / « À attendre »
si year > u                                      → past     « Passée ? » / « Passée »
span = u - f
si span > 1 et year >= u - (span > 4 ? 1 : 0)   → soon     « À boire vite »
si p présent et |year - p| <= 1                  → peak     « Apogée »
sinon                                            → ready    « Prête »
```

Donc « à boire vite » = les **2 dernières années** de la fenêtre si elle dure plus de 4 ans, la **dernière année** si elle dure 2 à 4 ans, jamais si elle dure 0 ou 1 an. « À boire vite » l'emporte sur « apogée ».

Priorité (tri « par urgence ») : `past 0, soon 1, peak 2, ready 3, wait 4, unknown 5`.

Cas de test (année 2026, sortie réelle de la fonction JS) :

| from | peak | until | résultat |
|---|---|---|---|
| 2028 | 2030 | 2035 | wait |
| 2026 | – | 2040 | ready |
| 2020 | 2026 | 2030 | peak |
| 2020 | 2027 | 2032 | peak |
| 2020 | 2023 | 2027 | soon |
| 2024 | 2025 | 2026 | soon |
| 2025 | 2026 | 2026 | peak (span 1 : jamais soon) |
| 2020 | 2022 | 2025 | past |
| – | – | 2030 | unknown |

**Couleur de maturité** (variables CSS `--m-*`) : wait `#7487a8`, ready `#79b36f`, peak `#e6be52`, soon `#e5823d`, past `#a5575a`, unknown `#6e625a`. Dans le plan de cave, chaque bouteille est un disque de la couleur du vin entouré d'un **anneau** de 2,5 px de la couleur de maturité (`box-shadow: 0 0 0 2.5px var(--mc)`), avec le millésime sur 2 chiffres (`'19`) ou « NM ».

### 6.2 Règles locales de garde (front, `guessGarde(w)`)

Chaque règle donne, par couleur, `[dès, apogée, jusqu'à]` en **années après le millésime**. On concatène `appellation, region, name, grapes` (non vides, séparés par un espace), et on prend la **première** règle dont la regex (insensible à la casse) matche **et** qui a une entrée pour la couleur du vin. Sinon on prend le défaut de la couleur, sinon le défaut `red`.

| # | Regex (JS, flag `i`) | red | white | rose | sparkling | sweet | fortified |
|---|---|---|---|---|---|---|---|
| 1 | `bordeaux\|médoc\|medoc\|pauillac\|margaux\|saint[- ]?julien\|saint[- ]?est[eè]phe\|pessac\|graves\|pomerol\|saint[- ]?[ée]milion` | 6,12,22 | 2,5,10 | | | 6,20,45 | |
| 2 | `sauternes\|barsac\|loupiac\|tokaj\|tokaji` | | 6,20,45 | | | 6,20,45 | |
| 3 | `bourgogne\|burgundy\|c[ôo]te de nuits\|c[ôo]te de beaune\|gevrey\|chambertin\|vosne\|pommard\|volnay\|nuits\|chablis\|meursault\|puligny\|chassagne\|beaune\|mercurey\|givry` | 4,8,15 | 3,6,12 | | | | |
| 4 | `beaujolais\|morgon\|fleurie\|moulin[- ]?[àa][- ]?vent\|brouilly\|juli[ée]nas\|chiroubles\|r[ée]gni[ée]` | 1,3,7 | | | | | |
| 5 | `c[ôo]te[- ]r[ôo]tie\|hermitage\|cornas\|saint[- ]?joseph\|crozes` | 5,10,18 | 3,6,12 | | | | |
| 6 | `rh[ôo]ne\|ch[âa]teauneuf\|gigondas\|vacqueyras\|lirac\|ventoux\|cairanne\|rasteau` | 3,7,14 | 1,3,6 | | | | |
| 7 | `loire\|chinon\|bourgueil\|saumur\|sancerre\|pouilly\|vouvray\|savenni[èe]res\|muscadet\|anjou\|montlouis` | 2,5,10 | 2,5,12 | | | 5,15,35 | |
| 8 | `alsace\|riesling\|gew[üu]rz\|pinot gris` | | 2,6,14 | | | 4,12,30 | |
| 9 | `champagne` | | | | 3,8,18 | | |
| 10 | `languedoc\|roussillon\|corbi[èe]res\|minervois\|pic saint\|faug[èe]res\|bandol\|provence\|cahors\|madiran\|sud[- ]ouest` | 3,7,14 | | | | | |
| 11 | `barolo\|barbaresco\|brunello\|amarone` | 7,14,25 | | | | | |
| 12 | `rioja\|ribera\|priorat\|chianti\|toscan\|bolgheri` | 4,9,18 | | | | | |
| 13 | `porto\|port\|banyuls\|maury\|rivesaltes\|xer[eè]s\|sherry\|madeira\|mad[èe]re` | | | | | 3,15,40 | 3,15,40 |
| — | **Défaut par couleur** | 3,6,10 | 1,3,6 | 0,1,2 | 0,2,4 | 4,12,30 | 2,10,30 |

Regex sans ancrage ni `\b` (sous-chaînes). L'ordre compte (Bordeaux avant Sauternes, Côte-Rôtie avant Rhône).

Calcul (`year` = `S.year`, la règle étant `[a, b, c]`) :
- **millésimé** (V) : `from = V + a`, `peak = V + b`, `until = V + c` ;
- **non millésimé** : `from = year`, `peak = year + min(b - a, 2)`, `until = year + max(c - a, 2)`.

Cas de test (année 2026, sortie réelle) :

| Vin | → from, peak, until |
|---|---|
| red 2018, region Bordeaux | 2024, 2030, 2040 |
| sweet 2015, Sauternes | 2021, 2035, 2060 (règle 2) |
| white 2022, Chablis | 2025, 2028, 2034 |
| red 2023, Morgon | 2024, 2026, 2030 |
| rose 2025, aucune info | 2025, 2026, 2027 (défaut) |
| sparkling NM, Champagne | 2026, 2028, 2041 |
| red 2020, Saint-Joseph | 2025, 2030, 2038 (règle 5) |
| white 2021, Côtes du Rhône / Rhône | 2022, 2024, 2027 (règle 6) |

**Quand la règle s'applique** (formulaire vin) : à l'ouverture d'un **nouveau** vin, à chaque changement de couleur, et sur `change` de millésime, appellation, région ou cépages, **sauf** si la garde a été touchée (saisie manuelle → `garde_source = "manual"`, ou remplie par Claude → `"claude"`). Le bouton « Suggestion » force la règle et remet `garde_source = "auto"`. En édition, la garde existante n'est pas recalculée.

### 6.3 Stats affichées (front)

Notations : `inCellar` = vins avec `in_cellar > 0`.

**Accueil** :
- Bouteilles = Σ `in_cellar`.
- Prêtes à boire = Σ `in_cellar` des vins de maturité `ready`, `peak` ou `soon`.
- Références = nombre de vins de `inCellar`.
- Valeur estimée = Σ `price × in_cellar` (prix absent = 0), en € sans décimales (`Intl` fr-FR).
- « À boire en priorité » = vins `past`, `soon` ou `peak`, triés par priorité puis `drink_until` croissant (absent = 9999).
- « Bientôt prêtes » = vins `wait` triés par `drink_from` croissant, 6 premiers, avec « encore N an(s) ».
- Répartition par couleur (barre empilée, en bouteilles) et top 6 des régions (clé = `region` ou `appellation` ou « Autre », en bouteilles).
- Salutation : < 6 h « Bonne nuit », < 18 h « Bonjour », sinon « Bonsoir » (heure du client).

**Carnet** : nb de dégustations, note moyenne des dégustations notées (1 décimale, « – » si aucune), « coup de cœur » = dégustation la mieux notée (à égalité, la plus récente, car tri stable sur la liste date DESC).

**Liste des vins** :
- recherche plein texte (sous-chaîne, minuscules) sur `name producer appellation region grapes vintage country` ;
- filtres : tous, prêts (`ready` ou `peak`), à boire vite (`soon`), à attendre (`wait`), ou par couleur ;
- « Inclure les bus » montre les vins à `in_cellar = 0` ;
- tris : urgence (priorité puis `drink_until`), millésime croissant (NM en dernier), ajout récent, nom (`localeCompare` fr), note moyenne décroissante.

⚠ Les filtres « Prêtes » / « À boire vite » du **plan de cave** sont différents de ceux de la **liste** : plan « Prêtes » = ready/peak/soon et « À boire vite » = soon/past/peak ; liste « Prêts » = ready/peak et « À boire vite » = soon seulement.

**Plan de cave** : en-tête « N bouteilles · M places » (N = bouteilles `in`, M = Σ rows×cols). Par zone : « placées / capacité ». Places nommées `A1`… (lettre = ligne `65 + row`, numéro = `col + 1`). Les zones `shelves` affichent une ligne d'étagère sous chaque rangée.

### 6.4 `/api/summary` (serveur)

Sur les vins avec ≥ 1 bouteille `in` (n = nb de bouteilles `in`), `year` = année locale :
- `bottles` = Σ n ;
- `ready` = Σ n des vins où `drink_from` est renseigné et `drink_from <= year <= (drink_until ou 9999)` ⚠ inclut apogée et « à boire vite » et accepte un `until` absent, donc **ne correspond pas** au « prêtes à boire » de l'accueil ;
- `drink_soon` = Σ n des vins avec `year <= drink_until <= year + 1` (autre définition que `soon` du front) ;
- `value` = `round(Σ price × n)` (entier) ;
- `drink_soon_names` = `"producer name vintage"` trimé, pour ces mêmes vins.

### 6.5 Ajout de bouteilles et rangement auto

- `quantity` clampé à 1..120 serveur (le front limite à 48).
- **Places libres** (`free_slots`) : zones par `sort, id` (ou une seule si `zone_id` est donné et truthy), puis ligne par ligne (`row` 0..rows-1), colonne par colonne. Une place est libre si aucune bouteille `in` ne l'occupe (calcul fait une fois, au premier tirage).
- `add_bottles` : pour chaque bouteille, prend la place libre suivante si `auto_place`, sinon (ou s'il n'y en a plus) elle va « à ranger ». `added_at = now()`.
- `autoplace` : bouteilles « à ranger » par id croissant, associées une à une aux places libres.

### 6.6 Déplacement / échange de places

`move(bid, zone_id, row, col)` :
1. Bouteille `bid` absente ou pas `in` → 404.
2. `zone_id is null` → la bouteille passe « à ranger ».
3. Zone absente, ou `row`/`col` hors `[0, rows)` / `[0, cols)` → 400.
4. S'il y a une autre bouteille `in` à cette place, elle prend **l'ancienne place** de `bid` (donc « à ranger » si `bid` n'était pas placée).
5. `bid` prend la place.

Côté UI : toucher une bouteille → feuille d'actions → « Déplacer » → mode déplacement (bannière) → toucher la place cible. Toucher une bouteille du plateau « À ranger » l'active directement en mode déplacement. Toucher une place vide hors mode déplacement → formulaire nouveau vin avec cette place pour la 1re bouteille.

### 6.7 Doublons au scan

Après une lecture d'étiquette (nouveau vin uniquement), le front cherche un vin existant avec même `producer` (non vide), même `name` et même `vintage` (`null` = `null`), après normalisation : NFD, accents retirés, minuscules, uniquement `[a-z0-9]`. S'il en trouve un, il propose « Ajouter des bouteilles à ce vin » au lieu de créer un doublon.

---

## 7. IA (Claude)

### 7.1 Mécanisme

- Exécutable : `~/.local/bin/claude` (Claude Code CLI). Auth = celle du compte Claude Code de l'utilisateur (`HOME` forcé dans l'unité systemd pour la trouver).
- Commande : `claude -p "<prompt>" --model sonnet --output-format text [--allowedTools Read]`, `timeout=150 s`.
- **Verrou global** non bloquant : un seul appel à la fois. Un second appel concurrent → 503 « Une demande à Claude est déjà en cours. »
- Code retour ≠ 0 → 503 avec les 300 premiers caractères de stderr/stdout.
- Parsing : regex gloutonne `\{.*\}` (DOTALL) sur stdout, du premier `{` au dernier `}`, puis `json.loads`. Pas de `{` → 503 « Réponse de Claude illisible. » (⚠ un JSON invalide lève `JSONDecodeError`, sous-classe de `ValueError` → **400**).
- Jamais appelé automatiquement ; seulement sur bouton (le mode scan enchaîne upload + lecture, mais à l'initiative de l'utilisateur).

### 7.2 Scan d'étiquette

`cwd = data/photos`, outil `Read` autorisé : Claude lit lui-même le fichier image. Prompt exact (`{photo}` = nom du fichier, `{year}` = année courante) :

```text
Lis l'image {photo} (étiquette de vin) avec l'outil Read.
Réponds UNIQUEMENT par un objet JSON, sans texte autour, avec ces clés (null si inconnu) :
name (cuvée), producer (domaine/château), appellation, region (ex: Bordeaux, Bourgogne, Vallée du Rhône),
country, color (un parmi red, white, rose, sparkling, sweet, fortified), vintage (entier), grapes (texte court),
size_ml (entier, 750 par défaut), drink_from, drink_peak, drink_until (années entières : fenêtre de garde
réaliste pour CE vin et CE millésime, selon ta connaissance de l'appellation et du producteur ; nous sommes en {year}),
garde_note (1 phrase en français qui justifie la garde).
```

Réponse attendue : `{name, producer, appellation, region, country, color, vintage, grapes, size_ml, drink_from, drink_peak, drink_until, garde_note}`. Le serveur ne valide que `color` (hors liste → `null`) et renvoie le reste tel quel.

Ce qu'en fait le front : copie dans le formulaire chaque champ non null et non vide (`producer name appellation vintage region country grapes drink_from drink_peak drink_until`) ; `size_ml` seulement s'il fait partie de 375/500/750/1500/3000 (sinon 750) ; `color` si présente ; si `drink_from` est renseigné → `garde_source = "claude"` et la garde n'est plus recalculée automatiquement ; affiche `garde_note`. **Rien n'est enregistré** avant validation par l'utilisateur.

### 7.3 Accord « Ce soir »

`cwd = data`, pas d'outil. Vins proposés = vins avec ≥ 1 bouteille `in`. Une ligne par vin :
`{id} | {color} | {producer} {name} | {appellation ou region} | {vintage ou "NM"} | {grapes} | garde {drink_from}-{drink_until}` (⚠ une garde absente s'écrit `None-None`). Prompt exact :

```text
Tu es sommelier. Plat de ce soir : « {dish} ». Nous sommes en {year}.
Voici MA cave (id | couleur | vin | appellation | millésime | cépages | fenêtre de garde) :
{cave}
Choisis 1 à 3 vins UNIQUEMENT dans cette liste, en privilégiant ceux qui sont dans leur fenêtre de garde.
Réponds UNIQUEMENT par un JSON : {"picks": [{"wine_id": <id>, "why": "<1 phrase en français>"}],
"tip": "<1 phrase : température de service / carafe, ou ce qui manque dans la cave pour ce plat>"}
```

Post-traitement : `picks` filtré aux `wine_id` présents dans la liste (comparaison d'entiers stricte), 3 au maximum ; `tip` et les autres clés sont renvoyés tels quels. Le front affiche les picks (lien vers la fiche) et le `tip` ; liste vide → « Aucun vin de la cave ne convient vraiment. » Le résultat est gardé en mémoire côté client (`ui.pairing`), pas en base.

---

## 8. Front : structure et dépendances

- `index.html` : coquille (`<main id="view">`, barre d'onglets Accueil / Cave / **+** / Vins / Carnet, feuille modale `#sheet`, toast, `<input type=file accept=image/* capture=environment>`). `lang="fr"`, méta PWA iOS.
- **Dépendance externe** : polices Google Fonts (Cormorant Garamond, Inter), chargées depuis `fonts.googleapis.com`. À embarquer pour un fonctionnement hors ligne / sans fuite vers Google (Phase 2).
- `manifest.webmanifest` : `name/short_name "Cave"`, `start_url "/"`, `display standalone`, couleurs `#14100f`, icônes 180, 512, svg. **Pas de service worker** (pas de mode hors ligne).
- Thème sombre unique (variables CSS sur `:root`). Couleurs des vins : red `#7d1a2e`, white `#e6d58a`, rose `#eba0a6`, sparkling `#f0e4b0`, sweet `#d99a2b`, fortified `#6a2c17`.
- Responsive : mobile d'abord, ≥ 560 px stats sur 4 colonnes, **≥ 1024 px mise en page bureau** (menu latéral, colonnes, panneaux à droite). Le bouton « + » ouvre directement l'appareil photo sur mobile, un choix « importer une photo / saisir à la main » sur bureau (`matchMedia("(min-width: 1024px)")`).
- Textes, formats de date (`fr-FR`) et devise (EUR) en dur dans `app.js`.
- Écrans : Accueil (stats, « Ce soir », priorités, bientôt prêtes, répartition), Cave (plan des zones, filtres, plateau « À ranger », légende maturité), Vins (recherche, filtres, tris), Fiche vin (photo, frise de garde SVG, infos, emplacements, dégustations, actions), Carnet (dégustations groupées par mois), Réglages (= emplacements des zones + export JSON).
- Pour la Phase 1, le front est **embarqué tel quel** : il ne dépend que des routes du §5 et de leurs JSON.

---

## 9. Spécificités Pi / maison à retirer ou paramétrer

| Élément | Où | Phase 2 |
|---|---|---|
| Chemins relatifs à `app.py` (`./data`, `./static`) | `app.py` | `CAVE_DATA_DIR`, statique embarqué |
| Port 8096 via `PORT`, écoute `0.0.0.0` | `app.py`, unité systemd | `CAVE_PORT` |
| CLI Claude `~/.local/bin/claude`, modèle `sonnet`, `HOME=/home/juiceee` dans l'unité | `app.py`, systemd | `AiProvider` HTTP (Anthropic / OpenAI-compatible), clé utilisateur |
| Unité systemd `cave.service` (`User=juiceee`, `WorkingDirectory=/home/juiceee/cave`, `Restart=always`) | `/etc/systemd/system/cave.service` | à remplacer par le binaire en Phase 1, Docker en Phase 3 |
| Carte homepage : groupe « Cave », widget `customapi` sur `http://<IP LAN du Pi>:8096/api/summary`, champs `bottles`, `ready`, `drink_soon`, `value` (suffixe « € »), refresh 5 min | config homepage (Docker) sur le Pi | `GET /api/stats` documenté ; garder `/api/summary` tant que la carte l'utilise |
| Accès distant via Tailscale (MagicDNS `http://pi:8096`) | réseau | rien dans le code ; documenter l'option `CAVE_AUTH=none` derrière Tailscale |
| Pi-hole | — | **aucune référence** trouvée (ni dans le code, ni d'enregistrement DNS « cave ») |
| Hostname `pi` | — | **pas en dur dans le code** ; seulement le nom Tailscale |
| Mention « Telegram » | commentaire de `/api/summary` | hors périmètre |
| Fuseau `Europe/Paris`, heure locale naïve | Pi | horodatage local conservé (à documenter) ou UTC + TZ en Phase 2 |
| Textes FR, `fr-FR`, EUR en dur | `app.js`, prompts | i18n FR/EN, devise à paramétrer |
| Google Fonts | `index.html` | polices embarquées |

Aucune clé API, aucun secret ni chemin vers des données perso dans le code.

---

## 10. Points d'attention pour le portage Rust

1. **Compatibilité JSON** : nombres entiers vs flottants (`price`, `rating`, `avg_rating` sont des REAL ; un prix `12.0` est sérialisé `12.0` par Python). Le front s'en accommode, mais l'export JSON changera légèrement si Rust écrit `12`.
2. **Types laxistes** : le front envoie des **chaînes** pour les nombres des formulaires (`"2019"`, `"15.5"`, `"12,50"`) et des chaînes vides. Le Rust doit accepter chaîne ou nombre et reproduire la normalisation §5.2.
3. **Champs absents ≠ null** dans `PUT /api/wines` (absent = inchangé, `""`/`null` = effacé).
4. **Erreurs** : garder le format `{"error": "..."}` et les codes 400/404/503/504.
5. **Concurrence** : verrou IA global non bloquant à conserver.
6. **Pas d'index** : pour quelques centaines de bouteilles c'est sans importance ; on peut en ajouter en v2 (pas en v1, pour garder le schéma identique).
7. **Logique métier dupliquée** : maturité et garde vivent dans le JS. Pour `domain` en Rust (Phase 1) : porter `maturity` et `guessGarde` avec les cas de test ci-dessus, même si le front garde sa propre copie jusqu'à la Phase 2.
8. **Comportements ⚠** listés plus haut : décider en Phase 1 s'ils sont reproduits (1:1 strict) ou corrigés, chaque correction étant une décision explicite.
