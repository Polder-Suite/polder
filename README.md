<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/header-dark.png">
  <img src="assets/header-light.png" alt="Polder Suite: On-call, Catalog, Work, Docs and Chat. With the screens of On-call and Catalog.">
</picture>

# Polder Suite

Polder Suite is a set of tools for teams that build and run software. You host it yourself. Polder Hub holds the logins for your installation, and every product works without the other products.

> [!WARNING]
> This is an early version. On-call decides who must be paged and shows it on screen, but it does not send messages or make calls yet. Do not rely on it for real alerts.

## Products

| Product | What it does | Status |
| --- | --- | --- |
| **Polder Hub** | Holds accounts, passwords and invitations for the whole installation | Runs |
| <img src="assets/on-call.svg" width="20" height="20" alt=""> **On-call** | Receives alerts, knows who is on call, escalates, and guides the team through an incident | Runs, does not deliver pages yet |
| <img src="assets/catalog.svg" width="20" height="20" alt=""> **Catalog** | Knows your services, who owns them, what depends on them and what changed | Runs |
| <img src="assets/work.svg" width="20" height="20" alt=""> **Work** | Tasks, bugs and sprints | Runs |
| <img src="assets/docs.svg" width="20" height="20" alt=""> **Docs** | Pages and runbooks | Runs |
| <img src="assets/chat.svg" width="20" height="20" alt=""> **Chat** | Team rooms, and a room for every incident | Planned |

## How it works

- **One program and one Postgres database per product, plus Polder Hub.** Hub handles signing in; alerts, workers, API tokens and open sessions keep working while Hub is down.
- **Everything goes through a public API.** The screens use the same calls as your own scripts.
- **AI agents can help through MCP.** An agent acts for a person, and cannot do things such as declare a serious incident or change a schedule.
- **Every change is logged,** with who made it.

The [API design](docs/api-design.md) describes the calls and the choices behind them.

## Get started

There is no installer yet, so you run it from the source. You need:

- [Rust](https://rustup.rs) and [just](https://just.systems)
- [Bun](https://bun.sh) 1.5 or newer
- Docker, or [your own Postgres](#without-docker)
- On Windows also the Visual Studio C++ build tools with a Windows SDK

```
just setup
just run hub
just run on-call
```

Open the address that Hub prints first. It asks for the setup code from the same output, and then you make your account. After that, open the address of On-call and choose "Connect to Polder Hub" to approve it in Hub. `just run catalog` starts Catalog, `just run work` starts Work and `just run docs` starts Docs in the same way.

## Development

| Command | What it does |
| --- | --- |
| `just setup` | Makes a database and picks a port for every product, and writes them to `.env` |
| `just check` | Checks formatting, lints and types |
| `just test` | Builds the screens and runs all tests |
| `just run on-call` | Builds the screens of a product and starts it |

While a product runs, `/health` on its port answers with `{"status":"ok"}`. [AGENTS.md](AGENTS.md) explains the layout of the code and the rules for changes.

### Open the screens

Start Hub first with `just run hub`, then start the products you want with `just run on-call`, `just run catalog`, `just run work` or `just run docs`. Open the address from `HUB_LISTEN_ADDR`, `LISTEN_ADDR`, `CATALOG_LISTEN_ADDR`, `WORK_LISTEN_ADDR` or `DOCS_LISTEN_ADDR` in `.env`. The first time, Hub asks for the setup code that it prints in its log, and you make your account. Products have no setup code of their own: on first visit, choose "Connect to Polder Hub" and approve the product in Hub.

Other people get an account in Hub through an invitation. Add someone on the People page in Hub, choose "Invite", and pass on the link that you get. It works once, for 7 days. Then give them access on the People page of each product they need.

To work on the screens, keep the product running and start a development server that reloads on every change:

```
cd web
bun run --filter @polder/on-call dev
```

It opens on port 5173, 5174 for `catalog`, 5175 for `work` or 5176 for `docs`, and sends API calls to the running product. The code is in `web/`: `ui` is shared, `hub`, `on-call`, `catalog`, `work` and `docs` are the apps.

### Running Polder Hub

The account that does the first setup makes the home workspace. To let anybody make a workspace of their own, set `OPEN_SIGN_UP=true` on Hub (`HUB_OPEN_SIGN_UP` in `.env`, which `just setup` sets to `true` for development). It is off by default. Only administrators of the home workspace connect and remove products, and every workspace uses them without seeing the others.

Every product requires `HUB_URL`, pointing to the public address of Polder Hub (for example `https://hub.acme.example`). `just run` fills this in from `.env`. Products refuse to start without it.

In `.env`, Hub uses variables with the `HUB_` prefix (`HUB_DATABASE_URL`, `HUB_LISTEN_ADDR`, `HUB_PUBLIC_URL`), and `just run hub` maps them to `DATABASE_URL`, `LISTEN_ADDR` and `PUBLIC_URL`. When running Hub directly or as a container image, set `DATABASE_URL`, `LISTEN_ADDR` and `PUBLIC_URL`. If Hub is moved to a new public address, update `HUB_URL` on each product and `PUBLIC_URL` on Hub; people stay linked because products recognize Hub by its installation id as well as its current issuer address.

If Hub is ever lost, an operator can print a single-use sign-in link on the server for an existing administrator of a product:

```
just run on-call sign-in noor
```

### Behind a proxy

Set the optional `PUBLIC_URL` when the address in the browser is not `LISTEN_ADDR`. You need it behind a proxy with https:

```
PUBLIC_URL=https://on-call.acme.example
```

It is a scheme and a host, with a port if there is one, and no path. Every product has its own address, so set it for each program and not once for both. With https the session cookie is then only sent over https. Without the right address, signing in and other changes in the screens can be refused.

### Links to the other products

The name at the top left opens a menu with your products, and what comes later. Tell each program where they are:

```
HUB_URL=https://hub.acme.example
ON_CALL_URL=https://on-call.acme.example
CATALOG_URL=https://catalog.acme.example
WORK_URL=https://work.acme.example
DOCS_URL=https://docs.acme.example
```

`HUB_URL` is required for products and has the same form as `PUBLIC_URL`. The product addresses are optional and ignore the address of the product that answers, so you can give the same list to each. They are only for links in the product switcher: the servers do not contact each other (only Hub is called for signing in and listing people). With an address for Catalog, On-call also links the services in alerts and incidents to it.

`just run` fills these in from `.env`. Set one yourself to use another address, or leave it empty to hide that product.

### Try the API

Make a token on the API tokens page, in the menu under your initials. You see it once, and can revoke it there.

You can also make one on the command line:

```
just run on-call token acme person noor all
```

Start the product with `just run on-call` and send the token as `Authorization: Bearer {token}`. The [API design](docs/api-design.md) describes the calls. The same token works for MCP on `/mcp`.

In Hub, a token like this is also the way back in when the only person with an account forgot the password. Make one in Hub and ask for a link:

```
just run hub token acme person noor all
curl -X PUT http://{hub-address}/v1/people/noor/sign-in-link -H "Authorization: Bearer {token}" -H "Content-Type: application/json" -d "{}"
```

Then open `http://{hub-address}/set-password#{secret}` with the secret from the answer.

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

The `Dockerfile` makes an image of one product, with its screens inside. This builds all of them, and then checks that each one starts:

```
docker buildx bake
.github/check-images.sh
```

An image needs `DATABASE_URL` and listens on port 4100. Give every product (and Hub) its own database name. On the first start the program creates that database, if the user in `DATABASE_URL` may do that. Behind https it also needs [`PUBLIC_URL`](#behind-a-proxy). Every product image also needs `HUB_URL` set to Hub's public address; Hub itself does not. The connection to Postgres is not encrypted, so keep it on a private network.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) explains how to send a change.

## Licence

Polder Suite is free software under the [GNU Affero General Public License, version 3](LICENSE). You may use, change and share it. If you change it and let others use your version over a network, you must offer them its source code too.

The fonts [Figtree](web/ui/src/fonts/Figtree-LICENSE.txt) and [IBM Plex Mono](web/ui/src/fonts/IBMPlexMono-LICENSE.txt) have their own licence, the SIL Open Font License 1.1.
