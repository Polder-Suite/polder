# Polder Suite: rules for coding agents

Polder Suite is a free, open source, self-hostable suite for teams that build and run software. Each product works alone or with the others: On-call (which includes incidents), Catalog, Work and Docs. On-call can receive events, answer who is on call and escalate. It does not deliver pages yet. The other products do not exist yet.

## Layout

- `crates/polder-core`: shared library. Tokens and permissions, errors, idempotency, audit log, MCP, configuration, database, logging. Its migrations use versions below 1000.
- `products/<name>`: one binary per product. `products/on-call` is the first.
- `products/on-call/src/rotation.rs` and `escalation.rs`: the pure logic. `worker.rs` runs it, `api/` and `tools.rs` expose it.
- `xtask`: the logic behind the `just` commands.
- `docs/api-design.md`: the API design for all products.
- `compose.yaml`: Postgres for development, shared by all worktrees.

## Commands

- `just setup`: run once per clone or worktree. Needs Docker, or an existing Postgres in `POLDER_DEV_POSTGRES` (see `README.md`). Creates a database and picks a port, both written to `.env`. Safe to run again.
- `just check`: formatting and lints.
- `just test`: all tests. Needs `just setup` first.
- `just run`: start On-call on the address in `.env`. `just run token ...` makes a token.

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
- A product must work without the other products and without a central service.
- Escalation logic is pure functions: no database and no real clock.

## Code

- No `unsafe`, and no `unwrap` outside tests.
- Never put secrets in logs or error messages.
- Test behaviour, including the failure case. Database tests use the real Postgres from `just setup`.
- Add a dependency only when the task needs it, through `[workspace.dependencies]`.

## Writing

- Public copy is plain and concrete. No slogans and no competitor names.
- Do not use the long dash.
