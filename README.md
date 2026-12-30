<img src="assets/icon.svg" width="64" height="64" alt="">

# Polder Suite

A self-hostable suite for teams that build and run software. It is in an early stage: there is nothing to use yet.

## Development

You need [Rust](https://rustup.rs), [just](https://just.systems), [Node](https://nodejs.org) 20.10 or newer and Docker. On Windows you also need the Visual Studio C++ build tools with a Windows SDK.

```
just setup
just check
just test
just run on-call
```

`just setup` writes a database URL and a port for every product to `.env`. While a product runs, `/health` on its port answers with `{"status":"ok"}`.

### Open the screens

`just run on-call` or `just run catalog` builds the screens and starts the product. Open the address from `LISTEN_ADDR` or `CATALOG_LISTEN_ADDR` in `.env`. The first time, the screens ask for the setup code that the program prints in its log, and you make your account.

To work on the screens, keep the product running and start a development server that reloads on every change:

```
cd web
npm run dev --workspace=on-call
```

It opens on port 5173, or 5174 for `catalog`, and sends API calls to the running product. The code is in `web/`: `ui` is shared, `on-call` and `catalog` are the two apps.

### Try the API

There are two products so far: `on-call` and `catalog`. Make a token for one of them. This also creates the workspace and the person:

```
just run on-call token acme person noor all
```

Start the product with `just run on-call` and send the token as `Authorization: Bearer {token}`. `docs/api-design.md` describes the calls. The same token works for MCP on `/mcp`.

On-call decides who must be paged and stores that, but does not send messages or make calls yet.

### Without Docker

`just setup` can use a Postgres 17 that you run yourself. Put `psql` on your `PATH` and create a user for development:

```
psql -U postgres -c "CREATE ROLE polder LOGIN CREATEDB PASSWORD 'polder'"
```

Then set this environment variable, without a database name at the end:

```
POLDER_DEV_POSTGRES=postgres://polder:polder@127.0.0.1:5432
```
