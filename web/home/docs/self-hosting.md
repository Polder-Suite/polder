# Self-hosting

You run one container with every product in it, next to a Postgres database.

| Way | Choose it when | Database |
| --- | --- | --- |
| [Railway](railway.md) | You want it running without a server of your own | Comes with the template |
| [Docker Compose](docker-compose.md) | You have a Linux server with Docker | In the same compose file |
| [Helm](helm.md) | You run Kubernetes | Bring your own |

## What you need

- **Postgres.** Every product gets its own database there, so the user must be allowed to create databases. We develop and test with Postgres 17.
- **An address.** For anyone but yourself, use https.
- **A way to log in:** GitHub or an OpenID Connect provider. You can set it up after the first start. See [Sign-in](sign-in.md).

## One program

The image `ghcr.io/polder-suite/polder-suite` runs every product under one address: Polder Hub at the root, and the others at `/on-call`, `/catalog`, `/work` and `/docs`.

| Tag | What it is |
| --- | --- |
| `latest` | The newest release. Use this one. |
| A version, such as `0.1.1` | That release |
| `edge` | The newest build of the main branch |

Because the products share one program and one address in the browser, a mistake in the screens of one could reach the data of the others, and running out of memory stops them all. To keep them apart, you can also [run each product on its own](operations.md#run-the-products-apart).

## After you install

Read [First steps](first-steps.md), then [Backups and updates](operations.md). Polder makes no backups by itself.
