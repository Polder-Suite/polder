# Desktop app with its own screens

Status: proposal. Nothing here is decided yet.

## Why

The proof of concept in `desktop/` shows the pages of a server. A server, or a
link on one of its pages, can therefore show anything in the app window, without
an address bar. With its own screens, the app runs only the code it was built
with and gets nothing but data from a server.

## What we want

- The screens of Hub, On-call, Catalog, Work and Docs, built into the app.
- app.poldersuite.com by default, and any other installation you add.
- Links that leave a server open in the normal browser.
- Sign-in in the normal browser, so any provider works, including Google.

Not in this plan: offline use, paging, mobile, and updates without a release.

## How it works

```
screens (web/*) -> Rust side of the app -> server API
                   keeps the session
```

**Screens.** The same React code as in `web/`, built into the app. The app
serves each product from its own `polder-app://` address and sets the
`polder-base` meta tag, as a server does.

**Requests.** The screens keep calling `/v1/...`. The Rust side receives those
calls, sends them to the open server and returns the answer. It adds the session
cookie and an `Origin` header with the server's address. So the screens never
see the session, there is no CORS to set up, and the API keeps its rules.

**Sign-in.**

1. The app opens `<server>/app-sign-in` in the browser with a PKCE challenge and
   a port on `127.0.0.1` that it listens on.
2. You sign in to Hub there as usual, and confirm that this app may sign in.
3. Hub sends a code, usable once and for a few minutes, to that port.
4. The app trades the code and the PKCE verifier for a session of its own.
5. For each product it runs the steps a browser runs today (`/v1/hub/start`,
   Hub's authorize call, `/v1/hub/finish`).

The session is kept in the password store of the operating system, one for each
server. It ends like any session: after 30 days, by signing out, or when you are
blocked.

Why not API tokens: Hub can make one token for several products, but a token may
not do what only a signed-in person may, such as changing roles or approving.

**Versions.** A server says which version of the app API it has. The app states
the oldest it works with and says so plainly when a server is older. New fields
can appear in `v1` at any time, so a newer server keeps working. This is only
true if we hold to that rule from the first release of the app.

## Security rules for the app

- The screens can reach the open server and nothing else. The content security
  policy refuses every other address, also for images.
- Server data is never run as code. Markdown in Docs needs a test for this.
- The Rust side sends a session only to the server it belongs to, and does not
  follow a redirect to another address.
- Only `https`, and `http` for this computer.
- The sign-in confirmation names the computer asking, and a code works once.

## Decisions to make first

These are hard to change later.

1. Sign-in by a session handed over from the browser, as above. The other way
   is a new kind of token that counts as a signed-in person.
2. The promise that `v1` does not break, and how long an old app keeps working.
3. Whether one app release may support older servers, and how far back.
4. Whether mobile uses the same sign-in. It should, with a `polder://` address
   in place of the port.

## Tasks

Each is one thread. Tasks 1 and 2 change an API contract, so Timo approves them
first. They also change `docs/api-design.md`.

| # | Task | Files | Done when |
|---|---|---|---|
| 1 | App sign-in in Hub | `products/hub`, `web/hub` | A test gets a session with the code and verifier, and fails with a wrong verifier, a used code and an old code |
| 2 | Version of the app API | `crates/polder-core`, `products/suite` | Every server answers with it without signing in |
| 3 | Screens stop assuming they come from the server | `web/ui`, `web/*` | Copied links, invitations and `curl` examples take the server address from one function, and `bun run test` passes |
| 4 | Requests and sessions in the app | `desktop/src` | Tests show a session goes only to its own server, and not along a redirect |
| 5 | Sign in from the app, Hub screens | `desktop` | You sign in through the browser and see Hub |
| 6 | The other four products | `desktop` | Each opens and can change something |
| 7 | Old and unreachable servers | `desktop` | Each shows a message of the app's own |
| 8 | Installers, signing and updates | `desktop`, `.github` | A signed installer updates itself to the next release |

Order: 1 to 5 prove the design. Stop and look again if 4 or 5 turn out much
harder than described. 3 is useful by itself and can start now. 8 needs
certificates for Windows and an Apple developer account, which cost money.

## To check during the work

- What `GET /v1/session` and the product menu need when a suite runs under one
  address, compared with separate addresses.
- File downloads and clipboard in the app window.
- Linux, where the system webview differs most.
