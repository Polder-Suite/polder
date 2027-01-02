# Polder Suite: rules for coding agents

Polder Suite is a free, open source, self-hostable suite for teams that build and run software. Polder Hub holds the logins for the whole installation. Each product works without the other products: On-call (which includes incidents), Catalog, Work and Docs. On-call can receive events, answer who is on call and escalate, but it does not deliver pages yet. Catalog knows services and other items such as servers and databases, their teams, how they are related and what changed. Work has projects, items, boards and cycles. Docs has collections of pages, suggestions and search. An organisation has workspaces: Hub owns them, every product keeps a copy, and projects, pages, schedules, policies and catalog items are each in one. People are admins or members of their organisation and members of workspaces, which can be private. Hub decides that too.

## Layout

- `crates/polder-core`: shared library. The server and command line of every product, tokens and permissions, sign-in and sessions, serving the screens, people, checked values (`domain.rs`), errors, idempotency, audit log, MCP, configuration, database, logging. Its migrations use versions below 1000.
- `crates/polder-testing`: helpers for the integration tests of the products.
- `products/<name>`: one binary and one database per product.
- `products/suite`: `polder-suite`, one binary that runs every product under one address, Hub at the root and the others under `/on-call`, `/catalog`, `/work` and `/docs`. Each keeps its own database.
- `products/on-call/src/schedules/rotation.rs` and `policies/escalation.rs`: the pure logic for whose turn it is and who is paged next. `worker.rs` runs it. An event is repaired in `events/domain.rs` instead of refused.
- `products/work`, `products/catalog` and `products/docs` are laid out by use case. `src/domain` has the rules and values, without database or HTTP: in Work `rank.rs` for the order on a board, `next.rs` for what to pick up next and `project.rs` for the status rules, in Catalog `relation.rs` for what breaks if an item breaks, and in Docs `edits.rs`, `passages.rs` and `tree.rs` for changing part of a text, splitting a page for search and the order of pages. `src/features/<group>/<use case>.rs` has one action with its request, handler, MCP tool and queries. Use cases share no code: copy a query or a type into the use case that needs it and trim it to what it uses. The exception is an action that is defined as other actions, such as a batch that creates and changes items, or saving a service, which saves an item. Every write to something in a workspace first takes the lock of the organisation in `shared.rs`: `begin_change` in Work and `lock_organisation` in Catalog and Docs. In Docs every use case that changes a page also writes its revision, and updates the search index when the title or text changes.
- `web/<name>`: the screens of a product. What is built in `web/<name>/dist` is read from disk in a debug build and is part of the binary in a release build.
- `web/home`: the public homepage and the documentation, static pages that no product serves. The documentation is the Markdown in `web/home/docs`, built into `/docs/` by `web/home/documentation.ts`. Change it with the feature it describes. `bun run --filter @polder/home dev` in `web` shows it on port 5180. `.github/workflows/homepage.yml` publishes it to GitHub Pages.
- `web` uses Bun for packages, scripts and builds. Do not use Node or npm. Run the tests with `bun run test`, not `bun test`.
- `xtask`: the logic behind the `just` commands.
- `docs/api-design.md`: the API design for all products.
- `Dockerfile` and `docker-bake.hcl`: the image of every product. `.github/workflows/images.yml` builds, checks and publishes them. Add a new product to all three and to `.github/check-images.sh`.
- `charts/polder-suite`: the Helm chart for the image of the suite. `.github/check-chart.sh` installs it in a cluster, and `.github/workflows/chart.yml` runs that and publishes the chart. Raise `version` in `Chart.yaml` with every change.
- `compose.yaml`: Postgres for development, shared by all worktrees.

## Commands

- `just setup`: run once per clone or worktree. Needs Docker, or an existing Postgres in `POLDER_DEV_POSTGRES` (see `README.md`). Creates a database and picks a port for every product, written to `.env`. Run it again after a new product was added. Safe to run again.
- `just check`: formatting and lints.
- `just test`: all tests. Needs `just setup` first.
- `just run hub`, `just run on-call`, `just run catalog`, `just run work` or `just run docs`: start Hub or a product on its address in `.env`. API tokens are made on the API tokens page of Hub. `just run suite` starts all of them in one program on its own address. Start Hub first so products can connect to it.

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
- Who may see and change which workspace is decided in `crates/polder-core/src/access.rs`. Every query on something that is in a workspace filters on it, every write checks it, and something hidden answers like something that does not exist. Nothing moves from one workspace to another. A new route or tool gets a case in the `tests/access.rs` of its product.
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
