# Backups and updates

## Backups

Polder makes no backups. Everything it keeps is in Postgres, in five databases: `polder_hub`, `polder_on_call`, `polder_catalog`, `polder_work` and `polder_docs`. Back them up together, and test that you can restore them. A managed Postgres can often do this for you.

With [Docker Compose](docker-compose.md):

```
for db in polder_hub polder_on_call polder_catalog polder_work polder_docs; do
  docker compose exec -T postgres pg_dump -U polder -Fc "$db" > "$db.dump"
done
```

To restore them, stop Polder, load each file and start it again:

```
docker compose stop polder
for db in polder_hub polder_on_call polder_catalog polder_work polder_docs; do
  docker compose exec -T postgres pg_restore -U polder --clean --if-exists -d "$db" < "$db.dump"
done
docker compose start polder
```

On a new server, start everything once first, so that the databases exist.

## Updates

Make a backup first. A new release changes the databases by itself when it starts, and an older release may not work with them after that.

| How you installed | How to update |
| --- | --- |
| Docker Compose | `docker compose pull && docker compose up -d` |
| Helm | `helm upgrade polder oci://ghcr.io/polder-suite/charts/polder-suite --namespace polder --values values.yaml` |
| Railway | Redeploy the service from its image |

## Nobody can log in

Whoever runs the server can make a link. With Docker Compose:

```
docker compose exec polder polder hub sign-in noor
```

`noor` is the key of a person who has all permissions and no linked account at the sign-in provider. Open the link within 10 minutes and log in at the provider. Add the name of the organisation after the key when several have someone with it.

If everyone with all permissions has a linked account that they can no longer use, make a token on the server and use it to invite a new person:

```
docker compose exec polder polder hub token acme person noor all

curl -X PUT https://polder.acme.example/v1/people/noor-new \
  -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{"name": "Noor"}'
curl -X PUT https://polder.acme.example/v1/people/noor-new/sign-in-link \
  -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{"role": "admin"}'
```

Open `https://polder.acme.example/invitation#SECRET` with the secret from the answer, and revoke the token.

On Kubernetes, put `kubectl exec --namespace polder deployment/polder-polder-suite -- polder` in front of the same commands, starting at `hub`.

## Run the products apart

Each product also has its own image: `polder-hub`, `polder-on-call`, `polder-catalog`, `polder-work` and `polder-docs` on `ghcr.io/polder-suite`. Each needs `DATABASE_URL` (a database of its own), `PUBLIC_URL` and `SUITE_SECRET`, and listens on port 4100.

- `SUITE_SECRET` is the same for Hub and every product: at least 32 characters without spaces, for example from `openssl rand -hex 32`. Anyone who has it can read the list of people and pose as a product.
- Every product needs `HUB_URL`, the address where people open Hub.
- Hub needs the address of each product you run, in `ON_CALL_URL`, `CATALOG_URL`, `WORK_URL` and `DOCS_URL`.
- Give the products the same addresses to link to each other from their menu.

Alerts, workers, API tokens and open sessions keep working while Hub is down.
