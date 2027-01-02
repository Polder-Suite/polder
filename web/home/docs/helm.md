# Helm

The Helm chart runs Polder Suite on Kubernetes: every product in one program, under one address.

You need:

- A Postgres server. The chart does not install one. The user must be allowed to create databases.
- An address with https, and an ingress controller or another way to get traffic to the service.

## Install

Put the settings that are secret in a secret:

```
kubectl create namespace polder
kubectl create secret generic polder --namespace polder \
  --from-literal=DATABASE_URL='postgres://polder:password@postgres.acme.example:5432/polder'
```

The connection is encrypted when the server offers it. Add `?sslmode=require` to the address to refuse one that is not.

Save this as `values.yaml`, with your own address:

```yaml
publicUrl: https://polder.acme.example
existingSecret: polder
ingress:
  enabled: true
  className: nginx
  tlsSecret: polder-tls
  annotations:
    cert-manager.io/cluster-issuer: letsencrypt
```

```
helm install polder oci://ghcr.io/polder-suite/charts/polder-suite --namespace polder --values values.yaml
```

Open the address. It asks how people log in, and shows what to set. Add the values to the secret and restart Polder. For GitHub that is:

```
kubectl patch secret polder --namespace polder --type merge \
  --patch '{"stringData": {"GITHUB_CLIENT_ID": "...", "GITHUB_CLIENT_SECRET": "..."}}'
kubectl rollout restart deployment/polder-polder-suite --namespace polder
```

Then open the address again. The log has the setup code for the first account:

```
kubectl logs deployment/polder-polder-suite --namespace polder | grep "setup code"
```

Then follow [First steps](first-steps.md).

## Only trying it out

Without a Postgres, a domain or a certificate, this runs Polder in a test cluster. The data is gone when the Postgres pod stops.

```
kubectl create namespace polder
kubectl run postgres --namespace polder --image postgres:17-alpine --port 5432 --expose \
  --env POSTGRES_USER=polder --env POSTGRES_PASSWORD=polder
helm install polder oci://ghcr.io/polder-suite/charts/polder-suite --namespace polder \
  --set publicUrl=http://localhost:4100 \
  --set databaseUrl=postgres://polder:polder@postgres:5432/polder
kubectl port-forward service/polder-polder-suite 4100:80 --namespace polder
```

Then open `http://localhost:4100` and follow the steps there. Add the sign-in values like this, with `github.` or `oidc.` settings, and start the `port-forward` again:

```
helm upgrade polder oci://ghcr.io/polder-suite/charts/polder-suite --namespace polder \
  --reuse-values --set github.clientId=... --set github.clientSecret=...
```

## Values

| Value | Meaning |
| --- | --- |
| `publicUrl` | Required. The address in the browser, without a path. |
| `existingSecret` | A secret of your own with `DATABASE_URL` and the sign-in settings. Recommended. |
| `databaseUrl` | The database, when you have no secret of your own. |
| `github.clientId`, `github.clientSecret` | To log in with GitHub. |
| `oidc.issuer`, `oidc.clientId`, `oidc.clientSecret`, `oidc.name` | To log in with an OpenID Connect provider. |
| `openSignUp` | `true` lets anyone who can log in make an organisation. |
| `extraEnv` | More environment variables, such as `TERMS_URL`. |
| `image.tag` | Empty installs the release of the chart. `edge` is the newest build. |
| `ingress`, `service`, `resources` | As usual in Kubernetes. |

The file [values.yaml](https://github.com/Polder-Suite/polder/blob/main/charts/polder-suite/values.yaml) explains every setting.

## Good to know

- It runs one copy and cannot run more yet. During an update Polder is away for a few seconds.
- To update, run `helm upgrade` with the same values. Each version of the chart installs one release of Polder.
- The chart makes no backups. See [Backups](operations.md#backups).
