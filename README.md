<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/header-dark.png">
  <img src="assets/header-light.png" alt="Polder Suite: On-call, Catalog, Work, Docs and Chat. With the screens of On-call and Catalog.">
</picture>

# Polder Suite

Polder Suite is a set of tools for teams that build and run software. You host it yourself. Polder Hub holds the logins for your installation, and every product works without the other products.

> [!WARNING]
> This is a free beta, an early version. On-call decides who must be paged and shows it on screen, but it does not send messages or make calls yet. Do not rely on it for real alerts.

## Products

| Product | What it does | Status |
| --- | --- | --- |
| **Polder Hub** | Holds accounts and invitations for the whole installation. People log in with GitHub or your own OpenID Connect provider. | Runs |
| <img src="assets/on-call.svg" width="20" height="20" alt=""> **On-call** | Receives alerts, knows who is on call, escalates, and guides the team through an incident | Runs, does not deliver pages yet |
| <img src="assets/catalog.svg" width="20" height="20" alt=""> **Catalog** | Knows your services, servers, databases and more, who owns them, how they depend on each other and what changed | Runs |
| <img src="assets/work.svg" width="20" height="20" alt=""> **Work** | Tasks, bugs and sprints | Runs |
| <img src="assets/docs.svg" width="20" height="20" alt=""> **Docs** | Pages and runbooks | Runs |
| <img src="assets/chat.svg" width="20" height="20" alt=""> **Chat** | Team rooms, and a room for every incident | Planned |

## How it works

- **One program and one Postgres database per product, plus Polder Hub.** Hub handles signing in; alerts, workers, API tokens and open sessions keep working while Hub is down.
- **Everything goes through a public API.** The screens use the same calls as your own scripts.
- **AI agents can help through MCP.** An agent acts for a person, and cannot do things such as declare a serious incident or change a schedule.
- **Every change is logged,** with who made it.

The [API design](docs/api-design.md) describes the calls and the choices behind them.

## Install it

The [documentation](https://poldersuite.com/docs/) explains each product and how to host it yourself.

| Where | How |
| --- | --- |
| Railway | [![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/deploy/polder-suite) There is nothing to fill in, and it brings its own Postgres. |
| Kubernetes | The [Helm chart](charts/polder-suite/README.md). Bring your own Postgres. |
| A server with Docker | [One container](#run-everything-in-one-container) next to a Postgres. |

Each one starts without a way to log in. Open its address: it asks how people log in, and shows what to set.

## Run everything in one container

The image `ghcr.io/polder-suite/polder-suite:edge` runs every product under one address: Polder Hub at the root, and the others at `/on-call`, `/catalog`, `/work` and `/docs`. People log in with [your own OpenID Connect provider](#openid-connect-sign-in) or with [GitHub](#github-sign-in), so first make a client or OAuth app there. This example uses a provider, with the redirect URL `http://localhost:4100/oidc`. Save it as `compose.yaml`, set the three `OIDC_` values in your environment and run `docker compose up`:

```yaml
services:
  polder:
    image: ghcr.io/polder-suite/polder-suite:edge
    environment:
      DATABASE_URL: postgres://polder:polder@postgres:5432/polder
      PUBLIC_URL: http://localhost:4100
      OIDC_ISSUER: ${OIDC_ISSUER}
      OIDC_CLIENT_ID: ${OIDC_CLIENT_ID}
      OIDC_CLIENT_SECRET: ${OIDC_CLIENT_SECRET}
    ports:
      - "127.0.0.1:4100:4100"
    restart: unless-stopped
  postgres:
    image: postgres:17-alpine
    environment:
      POSTGRES_USER: polder
      POSTGRES_PASSWORD: polder
    volumes:
      - postgres:/var/lib/postgresql/data

volumes:
  postgres:
```

Without a sign-in provider it starts too. It then asks how people log in, with GitHub, Google, Microsoft, GitLab or your own provider, and shows step by step what to set. The log shows the setup code for the first account. For others than yourself, put it behind https, set `PUBLIC_URL` to that address and use your own database password.

| Setting | Meaning |
| --- | --- |
| `DATABASE_URL` | Required. The Postgres server and how to log in. Add `?sslmode=require` to refuse a connection without encryption. Every product gets its own database there: `polder_hub`, `polder_on_call`, `polder_catalog`, `polder_work` and `polder_docs`. They are created when missing, if the user may do that. |
| `PUBLIC_URL` | Required. The address in the browser: a scheme and a host, without a path. |
| `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET` | To log in with an OpenID Connect provider. |
| `OIDC_NAME` | What the button calls that provider, such as `Acme login`. |
| `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET` | To log in with GitHub instead. Set these or the `OIDC_` ones, not both. |
| `OPEN_SIGN_UP` | `true` lets anybody make an organisation. |
| `TERMS_URL`, `PRIVACY_URL` | Your terms of service and privacy statement, if you run this for others. With both set, a new account needs them accepted. |
| `LISTEN_ADDR` | The image uses `0.0.0.0:4100`. |
| `HUB_DATABASE_URL`, `ON_CALL_DATABASE_URL`, `CATALOG_DATABASE_URL`, `WORK_DATABASE_URL`, `DOCS_DATABASE_URL` | Use this database for that product instead. |

It needs no `SUITE_SECRET` and no addresses of products. The API of a product is under its path, such as `/on-call/v1/events`. `/health` answers 200 when every product reaches its database. A product whose database does not work does not stop the others. The command line takes the product first:

```
docker compose exec polder polder on-call token acme person noor all
docker compose exec polder polder hub sign-in noor
```

All products share one program and one address in the browser: a mistake in the screens of one could reach the data of the others, and running out of memory stops them all. To keep them apart, run each product on its own.

## Get started

To work on Polder itself, run it from the source. You need:

- [Rust](https://rustup.rs) and [just](https://just.systems)
- [Bun](https://bun.sh) 1.5 or newer
- Docker, or [your own Postgres](#without-docker)
- On Windows also the Visual Studio C++ build tools with a Windows SDK

```
just setup
just run hub
just run on-call
```

People log in with GitHub or an OpenID Connect provider, so first [make an OAuth app](#github-sign-in) or [a client](#openid-connect-sign-in) and put its values in `.env`. Then open the address of Hub and press the button to log in. The address is `HUB_LISTEN_ADDR` in `.env`. Then open On-call and sign in: there is nothing to connect. `just run catalog`, `just run work` and `just run docs` start the other products in the same way.

## Development

| Command | What it does |
| --- | --- |
| `just setup` | Makes a database and picks a port for every product, and writes them to `.env` |
| `just check` | Checks formatting, lints and types |
| `just test` | Builds the screens and runs all tests |
| `just run on-call` | Builds the screens of a product and starts it |

`just run suite` starts every product in one program instead, on `SUITE_LISTEN_ADDR` in `.env`, with the same databases. To log in there, the callback URL of the GitHub app is `http://{SUITE_LISTEN_ADDR}/github`.

While a product runs, `/health` on its port answers with `{"status":"ok"}`. [AGENTS.md](AGENTS.md) explains the layout of the code and the rules for changes.

### Open the screens

Start Hub with `just run hub`, then the products you want. Their addresses are in `.env`. `just setup` lets anybody sign up, so logging in for the first time makes your organisation.

To invite others, add someone on the People page in Hub, choose "Invite" and pass on the link. Whoever opens it logs in at the provider and joins your organisation. It works once, for 7 days. Whoever has an account in your organisation can then sign in to every product.

People are managed in Hub only. Everybody is a member or an admin of the organisation: a member uses every product, an admin also invites people, gives roles and manages every workspace. A workspace is open, so everyone reads it and its members change it, or private, so only its members and organisation admins see that it exists.

To work on the screens, keep the product running and start a development server that reloads on every change:

```
cd web
bun run --filter @polder/on-call dev
```

It opens on port 5173, 5174 for `catalog`, 5175 for `work` or 5176 for `docs`, and sends API calls to the running product. The code is in `web/`: `ui` is shared, `hub`, `on-call`, `catalog`, `work` and `docs` are the apps.

### Running Polder Hub

Hub and every product need the same `SUITE_SECRET`: at least 32 characters without spaces, for example from `openssl rand -hex 32`. Anyone who has it can read the list of people and pose as a product, so keep it private. `just setup` writes one to `.env`.

Every product needs `HUB_URL`, the address where people open Hub. Hub needs the address of each product you run, in `ON_CALL_URL`, `CATALOG_URL`, `WORK_URL` and `DOCS_URL`. It only sends people back to those addresses. `just run` fills all of this in.

To let anybody make an organisation, set `OPEN_SIGN_UP=true` on Hub (`HUB_OPEN_SIGN_UP` in `.env`). It is off by default. Then only invited people get in, and on an empty installation Hub prints a setup code in its log for the first account. Organisations do not see each other.

### OpenID Connect sign-in

Hub works with a provider that has OpenID Connect discovery, such as Keycloak, Authentik, Google, GitLab or Microsoft Entra ID. Make a client (also called an application) there:

- Type: web application with a client secret, using the authorization code flow
- Redirect URL: `{PUBLIC_URL}/oidc`, such as `https://hub.acme.example/oidc`
- Scopes: `openid` and `profile`

Give Hub the issuer of the provider in `OIDC_ISSUER`, written exactly as the provider writes it, and the client in `OIDC_CLIENT_ID` and `OIDC_CLIENT_SECRET`. The issuer must be an https address, or on the same computer. In `.env` these have the `HUB_` prefix.

Who may log in at your provider is not who gets in: people still need an invitation, unless `OPEN_SIGN_UP` is on. With a provider that anybody can make an account at, such as Google, keep it off.

An installation has one provider. After a change, people log in again with an invitation to link their new account, and keep what they had.

### GitHub sign-in

To log in with GitHub, make an OAuth app. Hub does not start without a sign-in provider. Make one at GitHub under Settings, Developer settings, OAuth Apps, New OAuth App:

- Homepage URL: the address of Hub, such as `https://hub.acme.example`
- Authorization callback URL: `{PUBLIC_URL}/github`, such as `https://hub.acme.example/github`

Give Hub the client ID in `GITHUB_CLIENT_ID` and a client secret in `GITHUB_CLIENT_SECRET`, and set `PUBLIC_URL` to the same address. In development these are `HUB_GITHUB_CLIENT_ID` and `HUB_GITHUB_CLIENT_SECRET` in `.env`, and the callback URL is `http://{HUB_LISTEN_ADDR}/github`. Unless `HUB_OIDC_ISSUER` is set, `just setup` writes fake values there, so that Hub starts; GitHub refuses them until you replace them. Remove them when you use another provider.

To link to Hub from your own pages, use `/sign-in` and `/sign-up`. These always show the button, also to someone who is signed in already.

In `.env`, Hub uses variables with the `HUB_` prefix (`HUB_DATABASE_URL`, `HUB_LISTEN_ADDR`, `HUB_PUBLIC_URL`). Running Hub directly or as an image, use `DATABASE_URL`, `LISTEN_ADDR` and `PUBLIC_URL`.

Updating from a version with passwords: accounts stay, but passwords are gone, and an account without a linked account cannot log in until it accepts an invitation. An administrator who is still logged in can make one for the others on the People page. For the first one, run this on the server of Hub, open the link that it prints within 10 minutes and log in at the provider:

```
polder-hub sign-in noor
```

In development that is `just run hub sign-in noor`. Add the name of the organisation after the key when several have someone with it. What the person may do stays the same.

If Hub is lost, whoever runs a server can print a link that signs in to a product someone with all permissions once:

```
just run on-call sign-in noor
```

### Behind a proxy

Set the optional `PUBLIC_URL` when the address in the browser is not `LISTEN_ADDR`. You need it behind a proxy with https:

```
PUBLIC_URL=https://on-call.acme.example
```

It is a scheme and a host, with a port if there is one, and no path. Only [the one container](#run-everything-in-one-container) puts products under paths. Every product has its own address, so set it for each program and not once for both. With https the session cookie is then only sent over https. Without the right address, signing in and other changes in the screens can be refused.

### Links to the other products

The name at the top left opens a menu with your products. Give every program the same addresses:

```
HUB_URL=https://hub.acme.example
ON_CALL_URL=https://on-call.acme.example
CATALOG_URL=https://catalog.acme.example
WORK_URL=https://work.acme.example
DOCS_URL=https://docs.acme.example
```

They have the same form as `PUBLIC_URL`, and a program ignores its own. In a product the addresses of other products are only for links. `just run` fills these in from `.env`. Set one yourself to use another address, or leave it empty to hide that product.

### Try the API

Make a token on the API tokens page, under Settings in the menu. You see it once, and can revoke it there.

To connect a monitoring tool or a pipeline, choose a token for a service. It is of one workspace, the one you are in, and everything it sends goes there. An admin of the organisation or of that workspace can make one.

You can also make one on the command line:

```
just run on-call token acme person noor all
just run on-call token acme service monitoring events:write --workspace general
```

Without `--workspace`, a token for a service is of the oldest workspace.

Start the product with `just run on-call` and send the token as `Authorization: Bearer {token}`. The [API design](docs/api-design.md) describes the calls. The same token works for MCP on `/mcp`.

In Hub, a token like this is also the way back in when nobody can log in anymore, for example because the only administrator lost their account at the provider. Make one for a person with all permissions, and invite a new person with it:

```
just run hub token acme person noor all
curl -X PUT http://{hub-address}/v1/people/noor-new -H "Authorization: Bearer {token}" -H "Content-Type: application/json" -d "{\"name\": \"Noor\"}"
curl -X PUT http://{hub-address}/v1/people/noor-new/sign-in-link -H "Authorization: Bearer {token}" -H "Content-Type: application/json" -d "{\"role\": \"admin\"}"
```

Then open `http://{hub-address}/invitation#{secret}` with the secret from the answer, and revoke the token.

### Without Docker

`just setup` can use a Postgres 17 that you run yourself. Put `psql` on your `PATH` and create a user for development:

```
psql -U postgres -c "CREATE ROLE polder LOGIN CREATEDB PASSWORD 'polder'"
```

Then set this environment variable, without a database name at the end:

```
POLDER_DEV_POSTGRES=postgres://polder:polder@127.0.0.1:5432
```

### Build the images

The `Dockerfile` makes an image of one product, or of all of them in one program, with the screens inside. This builds all images, and then checks that each one starts:

```
docker buildx bake
.github/check-images.sh
```

The image of one product needs `DATABASE_URL` and `SUITE_SECRET`, and listens on port 4100. Hub also needs [a sign-in provider](#openid-connect-sign-in). Give every product (and Hub) its own database name. On the first start the program creates that database, if the user in `DATABASE_URL` may do that. Behind https it also needs [`PUBLIC_URL`](#behind-a-proxy). A product image also needs `HUB_URL`, and Hub the addresses of the products. The connection to Postgres is encrypted when the server offers it. Add `?sslmode=require` to `DATABASE_URL` to refuse one that is not, or `?sslmode=verify-full` to check its certificate too.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) explains how to send a change.

## Licence

Polder Suite is free software under the [GNU Affero General Public License, version 3](LICENSE). You may use, change and share it. If you change it and let others use your version over a network, you must offer them its source code too.

The fonts [Figtree](web/ui/src/fonts/Figtree-LICENSE.txt) and [IBM Plex Mono](web/ui/src/fonts/IBMPlexMono-LICENSE.txt) have their own licence, the SIL Open Font License 1.1.
