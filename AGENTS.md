# Polder Suite: rules for coding agents

Polder Suite is a free, open source, self-hostable suite for teams that build and run software. Polder Hub holds the logins for the whole installation. Each product works without the other products: On-call (which includes incidents), Catalog, Work and Docs. On-call can receive events, answer who is on call and escalate, but it does not deliver pages yet. Catalog knows services and other items such as servers and databases, their teams, how they are related and what changed. Work has projects, items, boards and cycles. Docs has collections of pages, suggestions and search. An organisation has workspaces: Hub owns them, every product keeps a copy, and projects, pages, schedules, policies and catalog items are each in one. People are admins or members of their organisation and members of workspaces, which can be private. Hub decides that too.

## Layout

- `crates/polder-core`: shared library. The server and command line of every product, tokens and permissions, sign-in and sessions, serving the screens, people, checked values (`domain.rs`), errors, idempotency, audit log, MCP, configuration, database, logging. Its migrations use versions below 1000.
- `crates/polder-testing`: helpers for the integration tests of the products.
- `products/<name>`: one binary and one database per product.
- `products/suite`: `polder-suite`, one binary that runs every product under one address, Hub at the root and the others under `/on-call`, `/catalog`, `/work` and `/docs`. Each keeps its own database.
- `products/on-call/src/rotation.rs` and `escalation.rs`: the pure logic. `worker.rs` runs it, `api/` and `tools.rs` expose it.
- `products/catalog/src/impact.rs`: the pure logic for what breaks if an item breaks. `items.rs` holds the items, and `services.rs` is the view of the services among them.
- `products/work/src/rank.rs`, `status.rs` and `next.rs`: the pure logic for the order on a board, the status rules and what to pick up next. `api/` and `tools.rs` expose it.
- `products/docs/src/edits.rs`, `passages.rs` and `tree.rs`: the pure logic for changing part of a text, splitting a page for search and the order of pages. `api/` and `tools.rs` expose it.
- `web/<name>`: the screens of a product. What is built in `web/<name>/dist` is read from disk in a debug build and is part of the binary in a release build.
- `web/home`: the public homepage, a static page that no product serves. `bun run --filter @polder/home dev` in `web` shows it on port 5180. `.github/workflows/homepage.yml` publishes it to GitHub Pages.
- `web` uses Bun for packages, scripts and builds. Do not use Node or npm. Run the tests with `bun run test`, not `bun test`.
- `xtask`: the logic behind the `just` commands.
- `docs/api-design.md`: the API design for all products.
- `Dockerfile` and `docker-bake.hcl`: the image of every product. `.github/workflows/images.yml` builds, checks and publishes them. Add a new product to all three and to `.github/check-images.sh`.
- `compose.yaml`: Postgres for development, shared by all worktrees.

## Commands

- `just setup`: run once per clone or worktree. Needs Docker, or an existing Postgres in `POLDER_DEV_POSTGRES` (see `README.md`). Creates a database and picks a port for every product, written to `.env`. Run it again after a new product was added. Safe to run again.
- `just check`: formatting and lints.
- `just test`: all tests. Needs `just setup` first.
- `just run hub`, `just run on-call`, `just run catalog`, `just run work` or `just run docs`: start Hub or a product on its address in `.env`. `just run catalog token ...` makes a token. `just run suite` starts all of them in one program on its own address. Start Hub first so products can connect to it.

`setup`, `check` and `test` print nothing on success. Use `cargo fmt --all` to fix formatting.
If you run `cargo` directly, load `.env` yourself. Only `just` does it for you.

## Working on a task

- One small task per thread. Every task names its files and a clear "done when".
- Stay inside the task. Ask before you make a choice that is hard to change later.
- A change to `crates/polder-core` or to an API contract is its own task, approved by Timo.
- Finish with `just check` and `just test`, and report failures as they are.

## Architecture

- API and MCP first: everything the screens can do goes through the public API.
- Backend: Rust, Axum and SQLx. Postgres is the only datastore, for the job queue too.
- Who may see and change which workspace is decided in `crates/polder-core/src/access.rs`. Every query on something that is in a workspace filters on it, every write checks it, and something hidden answers like something that does not exist. A new route or tool gets a case in the `tests/access.rs` of its product.
- A product must work without the other products. It needs Polder Hub for signing in, and nothing else may wait for Hub.
- Escalation logic is pure functions: no database and no real clock.
- Code is split by feature, and not by layer. A feature is a folder in `src` of its product with `domain.rs` (the values and rules, without database, clock or HTTP), `store.rs` (the queries), `http.rs` (the routes) and `tools.rs` (its MCP tools). `mod.rs` says what other features may use. A small feature can be one file. `crates/polder-core/src/people` is the example.
- Text from outside becomes a value of `polder_core::domain`, or of the feature's own `domain.rs`, in the handler or tool. Functions below that take the value and not a `&str`. A value is private inside and only its `parse` makes one.
- A function that writes in a workspace takes a `ChangeableWorkspace`, which only the access check makes.

## Code

- No `unsafe`, and no `unwrap` outside tests.
- Never put secrets in logs or error messages.
- Test behaviour, including the failure case. Database tests use the real Postgres from `just setup`.
- Add a dependency only when the task needs it, through `[workspace.dependencies]`.

## Writing

- Public copy is plain and concrete. No slogans and no competitor names.
- Do not use the long dash.
