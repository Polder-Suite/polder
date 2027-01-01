# Polder Suite on Kubernetes

This Helm chart runs Polder Suite: every product in one program, under one address. This is an early version. On-call decides who must be paged and shows it on screen, but it does not send messages or make calls yet.

You need:

- A Postgres server. The chart does not install one. The user must be allowed to create databases. The connection is encrypted when the server offers it. Add `?sslmode=require` to the address to refuse one that is not.
- An address with https, and an ingress controller or another way to get traffic to the service.

## Install

Put the settings that are secret in a secret:

```
kubectl create namespace polder
kubectl create secret generic polder --namespace polder \
  --from-literal=DATABASE_URL='postgres://polder:password@postgres.acme.example:5432/polder'
```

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

Open the address. It asks how people log in: with GitHub, Google, Microsoft, GitLab or your own provider. Follow the steps, add the values that it shows to the secret and start Polder again. For GitHub that is:

```
kubectl patch secret polder --namespace polder --type merge \
  --patch '{"stringData": {"GITHUB_CLIENT_ID": "...", "GITHUB_CLIENT_SECRET": "..."}}'
kubectl rollout restart deployment/polder-polder-suite --namespace polder
```

Then open the address again. The log has the setup code for the first account:

```
kubectl logs deployment/polder-polder-suite --namespace polder | grep "setup code"
```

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

Then open http://localhost:4100. Follow the steps there. For GitHub, add the two values like this. For another provider, use `oidc.issuer`, `oidc.clientId` and `oidc.clientSecret`. Then start the `port-forward` again, because Polder restarts:

```
helm upgrade polder oci://ghcr.io/polder-suite/charts/polder-suite --namespace polder \
  --reuse-values --set github.clientId=... --set github.clientSecret=...
```

## Settings

[values.yaml](values.yaml) explains every setting. What the settings of Polder itself mean is in the [README](../../README.md#run-everything-in-one-container).

## Good to know

- It runs one copy and cannot run more yet. During an update Polder is away for a few seconds.
- Each version of the chart installs one release of Polder. To update, run `helm upgrade` with the same values. Set `image.tag` to `edge` for the newest build instead.
- The chart makes no backups. Everything that Polder keeps is in Postgres, in the databases `polder_hub`, `polder_on_call`, `polder_catalog`, `polder_work` and `polder_docs`.
