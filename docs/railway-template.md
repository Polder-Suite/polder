# Railway template

This is what the template for [Railway](https://railway.com) contains. Railway keeps the template itself, so change both when a setting changes.

Make it from scratch under Workspace, Templates, New Template. Do not generate it from a running installation: that can copy its settings and secrets.

## Services

**Postgres**: the Postgres database that Railway offers, unchanged. It brings its own volume and a generated password.

**Polder Suite**:

| Setting | Value |
| --- | --- |
| Name | `Polder Suite`. It becomes part of the address. |
| Source | Docker image `ghcr.io/polder-suite/polder-suite:latest`, the newest release |
| Public networking | HTTP, port `4100` |
| Healthcheck path | `/health` |
| Icon | `https://raw.githubusercontent.com/Polder-Suite/polder/main/assets/icon.png` |

| Variable | Value | Description in the template |
| --- | --- | --- |
| `DATABASE_URL` | `${{Postgres.DATABASE_URL}}` | The Postgres server. Every product gets its own database there. |
| `PUBLIC_URL` | `https://${{RAILWAY_PUBLIC_DOMAIN}}` | The address in the browser, without a path. |
| `PORT` | `4100` | The port for the healthcheck. |
| `OPEN_SIGN_UP` | `false` | `true` lets anybody make an organisation. |
| `GITHUB_CLIENT_ID` | empty, optional | Leave empty at first. Polder shows how to get it once it runs. |
| `GITHUB_CLIENT_SECRET` | empty, optional | Leave empty at first. Polder shows how to get it once it runs. |

## Listing

| Field | Value |
| --- | --- |
| Name | `Polder Suite` |
| Description | On-call, service catalog, work tracking and docs for software teams |
| Category | Other |
| Icon | `https://raw.githubusercontent.com/Polder-Suite/polder/main/assets/icon.png` |

## Overview text

The rest of this page is the text for the overview of the template.

---

# Deploy and Host Polder Suite on Railway

Polder Suite is a free, open source set of tools for teams that build and run software: On-call, Catalog, Work and Docs, with one login. This is an early version. On-call decides who must be paged and shows it on screen, but it does not send messages or make calls yet.

## About Hosting Polder Suite

The template starts one program with every product, and one Postgres with a database for each product. People log in with GitHub, Google, Microsoft, GitLab or your own OpenID Connect provider:

1. Deploy this template. There is nothing to fill in.
2. Open the address of the Polder Suite service. It asks how people log in, and shows step by step what to do there, with the addresses to copy.
3. Add the values that it shows to the variables of the Polder Suite service, and deploy the change.
4. Open the address again. The setup code it asks for is in the deploy log of the Polder Suite service.

After that, invite others on the People page.

With your own domain, set `PUBLIC_URL` to it and change the addresses at your login provider too.

Services on the free plan of Railway sleep when nobody uses them. On-call does not escalate while it sleeps.

The template does not make backups. Redeploy the service from its image to update it.

## Common Use Cases

- Keep schedules, alerts and incidents in one place
- Know which services you have, who owns them and what depends on them
- Plan tasks and bugs on boards, and write pages and runbooks

## Dependencies for Polder Suite Hosting

- Postgres, which is part of the template
- An account at GitHub, Google, Microsoft, GitLab or another OpenID Connect provider

### Deployment Dependencies

- [Source code and documentation](https://github.com/Polder-Suite/polder)
- [Make a GitHub OAuth app](https://github.com/settings/developers)

### Why Deploy Polder Suite on Railway?

Railway is a singular platform to deploy your infrastructure stack. Railway will host your infrastructure so you don't have to deal with configuration, while allowing you to vertically and horizontally scale it.

By deploying Polder Suite on Railway, you are one step closer to supporting a complete full-stack application with minimal burden. Host your servers, databases, AI agents, and more on Railway.
