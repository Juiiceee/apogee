# Apogee derrière un reverse proxy

Apogee écoute en HTTP simple sur le port 8096. Pour y accéder hors de chez soi, on le place derrière un proxy qui fait le HTTPS.

Dans tous les cas :
- définir `APOGEE_BASE_URL=https://cave.example.org`, pour que le cookie de session soit marqué `Secure` ;
- accepter des requêtes d'au moins **12 Mo** (photo d'étiquette) ;
- laisser au moins **150 s** aux réponses : le scan et l'accord attendent l'IA.

## Caddy

Caddy obtient le certificat tout seul et n'a ni limite de taille ni délai trop court par défaut.

```caddy
cave.example.org {
	reverse_proxy apogee:8096
}
```

## Traefik (labels Docker)

```yaml
services:
  apogee:
    image: ghcr.io/juiiceee/apogee:latest
    restart: unless-stopped
    volumes:
      - apogee-data:/data
    environment:
      APOGEE_BASE_URL: https://cave.example.org
    labels:
      - traefik.enable=true
      - traefik.http.routers.apogee.rule=Host(`cave.example.org`)
      - traefik.http.routers.apogee.entrypoints=websecure
      - traefik.http.routers.apogee.tls.certresolver=letsencrypt
      - traefik.http.services.apogee.loadbalancer.server.port=8096

volumes:
  apogee-data:
```

Les noms `websecure` et `letsencrypt` sont ceux de la configuration Traefik habituelle : les adapter à la vôtre.

## nginx

nginx limite les requêtes à 1 Mo et attend 60 s par défaut : il faut relever les deux.

```nginx
server {
    listen 443 ssl;
    server_name cave.example.org;
    # ssl_certificate … ; ssl_certificate_key … ;

    client_max_body_size 12m;

    location / {
        proxy_pass http://127.0.0.1:8096;
        proxy_set_header Host $host;
        proxy_read_timeout 180s;
    }
}
```

## Connexion déléguée au proxy (Authelia, Authentik…)

Si le proxy authentifie déjà les utilisateurs, Apogee peut reprendre leur nom au lieu d'avoir ses propres comptes :

```yaml
environment:
  APOGEE_AUTH: proxy
  APOGEE_AUTH_HEADER: Remote-User   # en-tête rempli par le proxy
```

Apogee fait alors confiance à cet en-tête sans vérification. Le port 8096 ne doit donc être joignable que par le proxy : ne pas le publier (`ports:`) et passer par un réseau Docker commun.
