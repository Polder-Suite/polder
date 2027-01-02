# Railway

[Railway](https://railway.com) runs Polder and its database for you, in your own Railway account. Railway charges you for what it uses.

## Install

1. Open the [Polder Suite template](https://railway.com/deploy/polder-suite) and deploy it. There is nothing to fill in. It starts Polder Suite and a Postgres database.
2. Open the address of the Polder Suite service. It asks how people log in, and shows step by step what to do there, with the addresses to copy.
3. Add the values that it shows to the variables of the Polder Suite service, and deploy the change.
4. Open the address again. The setup code it asks for is in the deploy log of the Polder Suite service.

Then follow [First steps](first-steps.md).

## Use your own domain

1. In the settings of the Polder Suite service, add a custom domain and follow the DNS instructions.
2. Set the variable `PUBLIC_URL` to `https://your.domain`, without a path.
3. Change the homepage URL and the callback or redirect URL at your [sign-in provider](sign-in.md) to the new address.

## Variables

The template sets `DATABASE_URL`, `PUBLIC_URL`, `PORT` and `OPEN_SIGN_UP`. [Settings](settings.md) explains what you can set. Leave `PORT` at `4100`: Railway uses it for the health check.

## Good to know

- Services on the free plan of Railway sleep when nobody uses them. On-call does not escalate while it sleeps.
- The template makes no backups. See [Backups](operations.md#backups).
- To update, redeploy the service from its image. The image tag `latest` is the newest release.
