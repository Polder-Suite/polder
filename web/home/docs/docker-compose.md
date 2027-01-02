# Docker Compose

This runs Polder and Postgres on one server. You need Docker with Compose.

## Try it on your own computer

Save this as `compose.yaml` in an empty folder:

```yaml
services:
  polder:
    image: ghcr.io/polder-suite/polder-suite:latest
    environment:
      DATABASE_URL: postgres://polder:${POSTGRES_PASSWORD:-polder}@postgres:5432/polder
      PUBLIC_URL: ${PUBLIC_URL:-http://localhost:4100}
      GITHUB_CLIENT_ID: ${GITHUB_CLIENT_ID:-}
      GITHUB_CLIENT_SECRET: ${GITHUB_CLIENT_SECRET:-}
      OIDC_ISSUER: ${OIDC_ISSUER:-}
      OIDC_CLIENT_ID: ${OIDC_CLIENT_ID:-}
      OIDC_CLIENT_SECRET: ${OIDC_CLIENT_SECRET:-}
    ports:
      - "127.0.0.1:4100:4100"
    depends_on:
      - postgres
    restart: unless-stopped
  postgres:
    image: postgres:17-alpine
    environment:
      POSTGRES_USER: polder
      POSTGRES_PASSWORD: ${POSTGRES_PASSWORD:-polder}
    volumes:
      - postgres:/var/lib/postgresql/data
    restart: unless-stopped

volumes:
  postgres:
```

Then:

1. Run `docker compose up -d` and open `http://localhost:4100`.
2. The page asks how people log in. Follow its steps, and put the values it shows in a file named `.env` next to `compose.yaml`. For GitHub that is:

   ```
   GITHUB_CLIENT_ID=your-client-id
   GITHUB_CLIENT_SECRET=your-client-secret
   ```

3. Run `docker compose up -d` again and open the address again.
4. Find the setup code for the first account:

   ```
   docker compose logs polder | grep "setup code"
   ```

Then follow [First steps](first-steps.md).

## Put it on a server

For other people than yourself, use your own database password and https.

Point a domain name at the server and add these lines to `.env`. Choose the password before the first start: Postgres keeps the one it was made with. Use letters and digits only, because it goes into an address.

```
POSTGRES_PASSWORD=a-long-random-password
PUBLIC_URL=https://polder.acme.example
```

Any reverse proxy with https can go in front, and send everything to port 4100. If you have none, [Caddy](https://caddyserver.com) gets a certificate by itself. Add this under `services` in `compose.yaml`, with your own domain:

```yaml
  caddy:
    image: caddy:2
    command: caddy reverse-proxy --from polder.acme.example --to polder:4100
    ports:
      - "80:80"
      - "443:443"
    volumes:
      - caddy:/data
    restart: unless-stopped
```

And add `caddy:` under `volumes` at the bottom. Ports 80 and 443 must be reachable from the internet. Change the addresses at your [sign-in provider](sign-in.md) to the new domain, then run `docker compose up -d`.

## Commands

The command line takes the product first:

```
docker compose exec polder polder on-call token acme person noor all
docker compose exec polder polder hub sign-in noor
```

[Backups and updates](operations.md) has the commands for both.
