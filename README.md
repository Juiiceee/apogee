<p align="center">
  <img src="web/icon.svg" width="88" alt="">
</p>

<h1 align="center">Kve</h1>

<p align="center">
  <b>A self-hosted wine cellar that tells you what to open tonight.</b>
</p>

<p align="center">
  <a href="https://github.com/Juiiceee/kve/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Juiiceee/kve/ci.yml?branch=main&label=CI&style=flat-square" alt="CI"></a>
  <a href="https://github.com/Juiiceee/kve/releases/latest"><img src="https://img.shields.io/github/v/release/Juiiceee/kve?style=flat-square&color=c9a45c" alt="Latest release"></a>
  <a href="https://github.com/Juiiceee/kve/pkgs/container/kve"><img src="https://img.shields.io/badge/docker-ghcr.io%2Fjuiiceee%2Fkve-2496ED?style=flat-square&logo=docker&logoColor=white" alt="Docker image"></a>
  <img src="https://img.shields.io/badge/arch-amd64%20%7C%20arm64-555?style=flat-square" alt="amd64 and arm64">
  <img src="https://img.shields.io/badge/made%20with-Rust-b7410e?style=flat-square&logo=rust&logoColor=white" alt="Made with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Juiiceee/kve?style=flat-square&color=7a1f2b" alt="AGPL-3.0"></a>
</p>

<p align="center">
  <a href="https://github.com/Juiiceee/kve/stargazers"><img src="https://img.shields.io/github/stars/Juiiceee/kve?style=social" alt="GitHub stars"></a>
  <a href="https://github.com/Juiiceee"><img src="https://img.shields.io/github/followers/Juiiceee?style=social" alt="Follow on GitHub"></a>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#features">Features</a> ·
  <a href="#enabling-the-ai-optional">AI</a> ·
  <a href="#using-claude-code-instead-of-an-api-key">Claude Code</a> ·
  <a href="#faq">FAQ</a>
</p>

Kve maps your racks and wine fridges slot by slot, tracks each wine's drinking window, and shows at a glance what is ready, at its peak, or about to fade. An optional AI reads a photo of the label to fill in the form, suggests a bottle from *your* cellar for tonight's dish, and draws up a shopping list from what you like.

One ~3 MB Docker image, one data volume, runs fine on a Raspberry Pi. Your data stays on your machine.

![Kve on a phone: home, cellar map and a wine page](docs/screenshots/phone.png)

<details>
<summary><b>More screenshots</b>: adding a wine, the wine list, the tasting journal, the desktop layout</summary>

<br>

![Adding a wine, the wine list and the tasting journal on a phone](docs/screenshots/phone-2.png)

![The home page on a computer: how many bottles are ready to drink, year after year, and tonight's pairing](docs/screenshots/desktop-home.png)

![The cellar map on a computer: hovering a bottle shows what it is](docs/screenshots/desktop-cave.png)

</details>

<sub>Screenshots taken with sample data. Bottle photos from Wikimedia Commons, see the [credits](docs/screenshots/CREDITS.md).</sub>

## Features

- **Cellar map**: racks (grid) or wine fridges (shelves), slots named A1, A2…; tap to move or swap bottles, or place them automatically next to similar ones (same wine, then colour, drinking window and region). Racks are set up in a side panel with a live preview.
- **Drinking windows**: entered by hand, estimated by the AI, or guessed from built-in rules (region × colour × vintage). Every bottle is tagged *wait*, *ready*, *peak*, *drink soon* or *past*.
- **Tasting journal**: rating, dish, occasion and notes each time you open a bottle. *What you like* sums up your ratings, and you can add your own preferences (likes, dislikes, budget).
- **Sommelier** (with the AI): a list of six wines to buy, matching your taste or for discovery, built from your cellar and your journal. Mark each one *Bought* or *Not for me*, replace the rejected ones, and share the list. With the Anthropic API or Claude Code it can also look up new releases on the web.
- **Minimum stock**: keep at least N bottles of a wine or a style (say, two Champagnes ready to drink); the home page lists what to restock.
- **Shop prices** (off by default): current prices from wineandco.com, looked up when you add a wine and then every week, to estimate what your cellar is worth. When it is not sure of a wine, it asks you once; the others count at their purchase price.
- **Share a wine**: share or copy a wine's details as text, or tap the producer, appellation or grapes to copy them.
- **Optional AI**: label scan (take a photo on your phone, or paste or drop an image on desktop) and food pairing, with Anthropic, Ollama or any OpenAI-compatible API. Without it, everything else works.
- **Household accounts**: one shared cellar, several users, each with an optional photo. Or plug it behind your existing auth proxy.
- **Import**: CellarTracker and Vivino CSV exports, any spreadsheet saved as CSV (you map the columns), or a Kve JSON export.
- **Daily backups** of the database and photos, 7 days kept.
- **Mobile first**: installable on your phone's home screen; full desktop layout too.
- **French and English** interface.
- **Put the cellar in order**: similar wines together, or zone by zone by drinking window, colour, region, producer or vintage, in the order you choose. Kve works out the place of every bottle, shows before and after, then guides you one bottle at a time. Stop whenever you like.
- **Your currency**: pick it in the settings (euro by default). Your prices are converted at the day's rate (or one you type).
- **Homepage widget**: a stable `/api/stats` endpoint for [gethomepage](https://gethomepage.dev).

## Quick start

You need Docker with the Compose plugin, on any 64-bit Linux machine (amd64 or arm64), a Mac or Windows.

```sh
mkdir kve && cd kve
curl -O https://raw.githubusercontent.com/Juiiceee/kve/main/docker-compose.yml
docker compose up -d
```

Open `http://<your-machine>:8096` (on the machine itself: http://localhost:8096). On first launch Kve asks you to create the admin account. Then:

1. **Set up the cellar** (button at the top right of the Cellar page): add your racks or wine fridges, with a live preview.
2. **+ Add a wine**: fill in the form, or scan the label if the AI is on. To add many at once, pick **Several bottles**: take the photos one after another, check the list, and put everything away in one tap. At a restaurant, pick **Drinking now**: the wine goes straight to the journal with your rating, without entering the cellar.
3. Add the other members of your household in **Settings** (your name at the bottom of the sidebar; on a phone, the button at the top of the home page) **→ Household members**.

To install it on your phone, open the address in Safari (iPhone) or Chrome (Android) and use *Add to Home Screen*.

## Enabling the AI (optional)

Open **Settings → AI**, pick a provider, paste your key, press *Test*, save. No restart. With Kve accounts, only an administrator can do it; with `KVE_AUTH=none` or `proxy`, anyone who can open Kve can.

The key is kept in `ai.json`, in the data folder, readable by Kve only. It is never sent back to the browser, and it is not in the backups or the JSON export: after restoring on a new machine, type it again.

### With environment variables

If you prefer variables, they win: as soon as `KVE_AI_PROVIDER` is set, Settings no longer lets you change the AI.

`docker-compose.yml` has one ready-made block per provider. Uncomment **exactly one** block (all of its lines, by removing the leading `# `), put your key in it, then run `docker compose up -d` again.

| Block | Provider | You need |
|---|---|---|
| A | Anthropic API (Claude) | an API key from console.anthropic.com |
| B | DeepSeek | an API key from platform.deepseek.com |
| C | Ollama on the same machine | nothing to pay; also uncomment `extra_hosts`, and pull a vision model first (`ollama pull qwen2.5vl`) |
| D | Any other OpenAI-compatible API (OpenRouter, Mistral…) | same as B, with that service's URL, model and key |

For example, DeepSeek (block B) looks like this once uncommented:

```yaml
      KVE_AI_PROVIDER: openai_compat
      KVE_AI_BASE_URL: https://api.deepseek.com
      KVE_AI_MODEL: deepseek-flash
      KVE_AI_API_KEY: sk-...
```

`KVE_AI_PROVIDER` is the *kind* of API (`anthropic` or `openai_compat`), not the model name: the model goes in `KVE_AI_MODEL`.

If something is wrong, Kve still starts, without AI, and **Settings** shows what to fix (so does `docker compose logs kve`).

On Linux, Ollama listens only on `127.0.0.1` by default: start it with `OLLAMA_HOST=0.0.0.0` so the container can reach it.

Data is sent to the provider only when you press a button: the label photo for *Read the label*; the dish and your wine list for *Pair*; for the *Sommelier*, your wine list, a taste summary (favourite regions and grapes, your three best-rated wines, your preferences and usual prices) and its earlier suggestions. Your tasting notes are never sent. The label scan needs a model that accepts images.

## Using Claude Code instead of an API key

Already signed in to [Claude Code](https://docs.claude.com/en/docs/claude-code) with your Claude subscription? Use the **[kve-claude](https://github.com/Juiiceee/kve-claude)** image instead: the same Kve, with Claude Code inside.

```yaml
    image: ghcr.io/juiiceee/kve-claude:latest
```

You sign in once inside the container (`docker exec -it kve claude`, then `/login`), and the session is kept in a volume. The image is rebuilt automatically from every Kve release. Setup and details are in [its README](https://github.com/Juiiceee/kve-claude#readme).

## Configuration

Set through environment variables in `docker-compose.yml`. The AI, the currency and the shop prices are chosen in the app.

| Variable | Default | Description |
|---|---|---|
| `KVE_PORT` | `8096` | HTTP port. |
| `KVE_DATA_DIR` | `/data` | Database, photos and backups. |
| `KVE_BASE_URL` | — | Public URL, e.g. `https://cave.example.org`. If it starts with `https://`, the session cookie is marked `Secure`. Needed with `KVE_AUTH=none` if you open Kve by a domain name of your own. |
| `KVE_LANG` | `fr` | Default language, `fr` or `en`. Each device can switch in Settings. The AI answers in the chosen language. |
| `KVE_AUTH` | `local` | `local`: Kve accounts. `none`: no login, only if access is already restricted (VPN, Tailscale); Kve then answers only on an IP address, a local name (`nas`, `nas.local`, `*.ts.net`…) or the name in `KVE_BASE_URL`. `proxy`: user name taken from a header set by your auth proxy. |
| `KVE_AUTH_HEADER` | `Remote-User` | Header read in `proxy` mode. |
| `KVE_AI_PROVIDER` | chosen in Settings | `none`, `anthropic` or `openai_compat`. Once set, the AI can no longer be changed in Settings. |
| `KVE_AI_API_KEY` | — | Required for `anthropic`, optional for `openai_compat`. |
| `KVE_AI_BASE_URL` | Anthropic API | Required for `openai_compat`. |
| `KVE_AI_MODEL` | `claude-opus-5-5` | Required for `openai_compat`. |
| `KVE_STATS_TOKEN` | — | Token that opens `GET /api/stats` (and nothing else) without a session. |

More details, in French for now: [`docs/CONFIG.md`](docs/CONFIG.md).

## Updating

```sh
docker compose pull
docker compose up -d
```

Database migrations run automatically on startup. Phones and desktop apps reload the new version by themselves the next time they come to the foreground.

### Coming from Apogee

Kve was called Apogee until version 0.4. Nothing breaks if you do nothing: `ghcr.io/juiiceee/apogee` still gets every new version and the `APOGEE_*` variables still work.

To switch, **keep your `docker-compose.yml`** and change only the `image:` line to `ghcr.io/juiiceee/kve:latest`. Do not rename the folder, the service or the volume, and do not download the new file over yours: Docker would start an empty cellar next to the old one.

## Backups

Every day Kve writes `backups/kve-YYYY-MM-DD.tar` (database + photos) in its data volume and keeps the last 7. The container runs on UTC.

The same daily pass deletes label photos that no wine uses any more (wine deleted, photo replaced) once they are more than 7 days old, so every kept backup still has them.

Copy them somewhere else from time to time. With the default named volume:

```sh
docker compose cp kve:/data/backups ./backups
```

To restore one (example with the backup of 2026-12-16):

```sh
docker compose stop
docker run --rm -v kve_kve-data:/data alpine tar -xf /data/backups/kve-2026-12-16.tar -C /data
docker compose start
```

`kve_kve-data` is `<folder name>_kve-data`; `docker volume ls` lists it. Restoring also signs everyone out.

## Running without Docker

Each [release](https://github.com/Juiiceee/kve/releases) ships static Linux binaries (no dependencies):

```sh
curl -LO https://github.com/Juiiceee/kve/releases/latest/download/kve-x86_64-linux   # or kve-aarch64-linux
chmod +x kve-x86_64-linux
mkdir -p data
KVE_DATA_DIR=./data ./kve-x86_64-linux
```

Check the download against `SHA256SUMS` from the same release. To run it as a service, use a systemd unit with `Environment=KVE_DATA_DIR=...` and `Restart=always`.

## Behind a reverse proxy

See [`docs/REVERSE_PROXY.md`](docs/REVERSE_PROXY.md) for Caddy, Traefik and nginx examples, and for delegating login to Authelia or Authentik. In short: allow 12 MB request bodies and 150 s responses, and set `KVE_BASE_URL`.

## Security and privacy

- **Nothing leaves your machine** unless you enable the AI: no analytics, no third-party fonts or scripts. With the AI on, data is sent only when you press a button (see [Enabling the AI](#enabling-the-ai-optional) for what each one sends).
- **Passwords** are hashed with Argon2id. Five wrong attempts lock the user name for a minute.
- **Sessions** use an HttpOnly, SameSite cookie (Secure when `KVE_BASE_URL` is HTTPS). The database stores only a SHA-256 hash of each session token, so a copy of the database cannot be used to sign in.
- **Your API key** stays in `ai.json` in the data folder (readable by Kve only), or in your environment. It is never written to the database, the logs or the backups, and never sent back to the browser.

Found a security issue? Please open a [private security advisory](https://github.com/Juiiceee/kve/security/advisories/new) rather than a public issue.

## Homepage widget

```yaml
- Cellar:
    icon: mdi-glass-wine
    href: https://cave.example.org
    widget:
      type: customapi
      url: http://kve:8096/api/stats
      headers:
        Authorization: Bearer <KVE_STATS_TOKEN>
      mappings:
        - field: bottles
          label: Bottles
        - field: ready
          label: Ready
        - field: drink_soon
          label: Drink soon
```

## FAQ

**Do I need an AI provider?**
No. Without one, the scan, pairing and sommelier are hidden, and drinking windows come from your input or the built-in rules.

**Where is my data, and who sees it?**
In the `/data` volume on your machine: a SQLite database and the photos. Nothing leaves it, except what an AI feature sends to the provider you configured, at the moment you use it (see [Enabling the AI](#enabling-the-ai-optional)).

**Can I use my Claude subscription instead of an API key?**
Yes, with the [kve-claude](https://github.com/Juiiceee/kve-claude) image (see [Using Claude Code](#using-claude-code-instead-of-an-api-key)). You sign in yourself, inside the container; Kve never asks for, stores or handles Claude credentials. With the bare binary, the `claude_cli` provider in `docs/CONFIG.md` uses the Claude Code already installed on the machine. Ollama is the free alternative.

**What hardware does it need?**
Any 64-bit Linux box with a few tens of MB of RAM: a Raspberry Pi Zero 2 W is enough for a household.

**I use a host folder (`./data:/data`) and it fails with "permission denied".**
The image runs as user 65532. Run `sudo chown 65532:65532 data`, or add `user: "1000:1000"` (your own uid and gid) to the service.

## Support

If Kve is useful to you, a star on GitHub helps other wine lovers find it. Bugs and ideas are welcome in the [issues](https://github.com/Juiiceee/kve/issues).

## License

[AGPL-3.0](LICENSE). You can self-host, modify and share it; if you offer a modified version to others over a network, you must publish your changes.

The font, [Geist](https://github.com/vercel/geist-font), is embedded under the [SIL Open Font License](licenses/Geist-OFL.txt). Kve loads nothing from third-party servers.
