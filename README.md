<img src="assets/icon.svg" width="64" height="64" alt="">

# Polder Suite

A self-hostable suite for teams that build and run software. It is in an early stage: there is nothing to use yet.

## Development

You need [Rust](https://rustup.rs), [just](https://just.systems) and Docker. On Windows you also need the Visual Studio C++ build tools with a Windows SDK.

```
just setup
just check
just test
just run on-call
```

`just setup` writes a database URL and a port for every product to `.env`. While a product runs, `/health` on its port answers with `{"status":"ok"}`.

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
