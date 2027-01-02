# API and tokens

Everything the screens can do goes through the public API, and you can use the same calls.

## Addresses

In the [one container](self-hosting.md), the API of a product is under its path:

| Product | API |
| --- | --- |
| Hub | `https://polder.acme.example/v1` |
| On-call | `https://polder.acme.example/on-call/v1` |
| Catalog | `https://polder.acme.example/catalog/v1` |
| Work | `https://polder.acme.example/work/v1` |
| Docs | `https://polder.acme.example/docs/v1` |

## Tokens

A token belongs to one product. Make it in that product under Settings, API tokens. You see it once, and can revoke it there.

| Who uses it | What it can do |
| --- | --- |
| Me, in a script or tool | Acts as you |
| An agent that acts for me | Acts for you, with limits on what agents may do |
| A service, such as a CI pipeline | Belongs to one workspace, and to no person |

Choose only the permissions it needs, and an end date. A personal or agent token never does more than you may do yourself. Send it with every call:

```
Authorization: Bearer TOKEN
```

You can also make one on the server. The permissions are `all`, or a list separated by commas:

```
docker compose exec polder polder on-call token acme person noor all
docker compose exec polder polder on-call token acme service monitoring events:write --workspace general
```

## Rules

- Lists take `?limit=` and `?cursor=`, and answer `items` and `next_cursor`.
- Every `POST` accepts an `Idempotency-Key`, so a retry does not do the same thing twice.
- Errors have a `code`, a `title` and a `fix` that says what to do.
- Times are RFC 3339 in UTC.
- The version we host has [limits](limits.md). A refused call has the code `limit_reached`.

The [API design](https://github.com/Polder-Suite/polder/blob/main/docs/api-design.md) describes the calls and the choices behind them.
