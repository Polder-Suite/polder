# Railway template

This is what the template for [Railway](https://railway.com) contains. Railway keeps the template itself, so change both when a setting changes.

Make it from scratch under Workspace, Templates, New Template. Do not generate it from a running installation: that can copy its settings and secrets.

## Services

**Postgres**: the Postgres database that Railway offers, unchanged. It brings its own volume and a generated password.

**Polder Suite**:

| Setting | Value |
| --- | --- |
| Source | Docker image `ghcr.io/polder-suite/polder-suite:edge` |
| Public networking | HTTP, port `4100` |
| Healthcheck path | `/health` |
| Icon | `https://raw.githubusercontent.com/Polder-Suite/polder/main/assets/logo.png` |

| Variable | Value | Description in the template |
| --- | --- | --- |
| `DATABASE_URL` | `${{Postgres.DATABASE_URL}}` | The Postgres server. Every product gets its own database there. |
| `PUBLIC_URL` | `https://${{RAILWAY_PUBLIC_DOMAIN}}` | The address in the browser, without a path. |
| `PORT` | `4100` | The port for the healthcheck. |
| `OPEN_SIGN_UP` | `false` | `true` lets anybody make an organisation. |
| `GITHUB_CLIENT_ID` | empty, required | The client ID of your GitHub OAuth app. Make one at https://github.com/settings/developers |
| `GITHUB_CLIENT_SECRET` | empty, required | A client secret of the same GitHub OAuth app. |

## Overview text

The rest of this page is the text for the overview of the template.

---

# Deploy and Host Polder Suite with Railway

Polder Suite is a free, open source set of tools for teams that build and run software: On-call, Catalog, Work and Docs, with one login. This is an early version. On-call decides who must be paged and shows it on screen, but it does not send messages or make calls yet.

## About Hosting Polder Suite

The template starts one program with every product, and one Postgres with a database for each product. People log in with GitHub, so you need a GitHub OAuth app:

1. Make an OAuth app at https://github.com/settings/developers. You do not know your address yet, so use `https://example.com` for both URLs.
2. Deploy this template with the client ID and a client secret of that app.
3. Copy the address of the Polder Suite service in Railway. In the OAuth app, set the homepage URL to that address and the authorization callback URL to that address with `/github` at the end.
4. Open the address. The setup code it asks for is in the deploy log of the Polder Suite service.

After that, invite others on the People page.

With your own domain, set `PUBLIC_URL` to it and change the two URLs of the OAuth app. To log in with an OpenID Connect provider instead, remove the two `GITHUB_` variables and set `OIDC_ISSUER`, `OIDC_CLIENT_ID` and `OIDC_CLIENT_SECRET`. The redirect URL is your address with `/oidc` at the end.

Services on the free plan of Railway sleep when nobody uses them. On-call does not escalate while it sleeps.

The template does not make backups. Redeploy the service from its image to update it.

## Common Use Cases

- Keep schedules, alerts and incidents in one place
- Know which services you have, who owns them and what depends on them
- Plan tasks and bugs on boards, and write pages and runbooks

## Dependencies for Polder Suite Hosting

- Postgres, which is part of the template
- A GitHub OAuth app or an OpenID Connect provider

### Deployment Dependencies

- [Source code and documentation](https://github.com/Polder-Suite/polder)
- [Make a GitHub OAuth app](https://github.com/settings/developers)
