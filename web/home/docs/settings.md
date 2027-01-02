# Settings

Settings are environment variables of the container.

## The suite

| Setting | Meaning |
| --- | --- |
| `DATABASE_URL` | Required. The Postgres server and how to log in, such as `postgres://user:password@host:5432/polder`. The databases `polder_hub`, `polder_on_call`, `polder_catalog`, `polder_work` and `polder_docs` are created there when missing, if the user may do that. |
| `PUBLIC_URL` | Required. The address in the browser: a scheme and a host, without a path. With https, the session cookie is only sent over https. |
| `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET` | To [log in](sign-in.md) with GitHub. |
| `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET`, `OIDC_NAME` | To log in with an OpenID Connect provider instead. Set these or the `GITHUB_` ones, not both. |
| `OPEN_SIGN_UP` | `true` lets anybody make an organisation. Off by default. |
| `BETA_LIMITS` | `true` gives every organisation the [limits](limits.md) of the version we host. It also deletes events of On-call after 90 days. Off by default. |
| `TERMS_URL`, `PRIVACY_URL` | Your terms of service and privacy statement, if you run this for others. With both set, a new account has to accept them. |
| `LISTEN_ADDR` | Where the program listens. The image uses `0.0.0.0:4100`. |
| `HUB_DATABASE_URL`, `ON_CALL_DATABASE_URL`, `CATALOG_DATABASE_URL`, `WORK_DATABASE_URL`, `DOCS_DATABASE_URL` | Use this database for that product instead. Every product needs its own. |

Add `?sslmode=require` to a database address to refuse a connection without encryption, or `?sslmode=verify-full` to check the certificate too.

The suite needs no `SUITE_SECRET` and no addresses of products.

## Health

`GET /health` answers 200 when every product reaches its database, and lists them. A product whose database does not work does not stop the others.
