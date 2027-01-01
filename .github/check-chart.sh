#!/usr/bin/env bash
# Installs the chart in the cluster of kubectl, first without a way to log in and then with
# one, and checks what people get. Usage: .github/check-chart.sh
set -euo pipefail

chart=charts/polder-suite
space=polder-check
url=https://polder.invalid

show() {
  kubectl get pods --namespace "$space" || true
  kubectl describe pods --namespace "$space" | tail -n 40 || true
  kubectl logs --namespace "$space" deployment/polder-polder-suite --tail 40 || true
}
trap 'show >&2' ERR

# Through the service, as an ingress would do it.
fetch() {
  kubectl get --raw "/api/v1/namespaces/$space/services/polder-polder-suite:http/proxy$1"
}

helm lint "$chart" --set publicUrl="$url" --set databaseUrl=postgres://a:b@c/d

kubectl create namespace "$space"
kubectl run postgres --namespace "$space" --image postgres:17-alpine --port 5432 --expose \
  --env POSTGRES_USER=polder --env POSTGRES_PASSWORD=polder
kubectl wait --namespace "$space" --for condition=Ready pod/postgres --timeout 120s

install() {
  helm upgrade --install polder "$chart" --namespace "$space" --wait --timeout 3m \
    --set publicUrl="$url" \
    --set databaseUrl=postgres://polder:polder@postgres:5432/polder "$@"
}

install
fetch /health | grep -q '"setup"'
echo "starts without a way to log in"

install --set github.clientId=fake-client-id --set github.clientSecret=fake-client-secret \
  --set ingress.enabled=true
fetch /health | grep -q '"status":"ok"'
kubectl logs --namespace "$space" deployment/polder-polder-suite | grep -q 'setup code'
[ "$(kubectl get ingress --namespace "$space" polder-polder-suite \
  --output jsonpath='{.spec.rules[0].host}')" = polder.invalid ]
echo "starts again with one, and runs every product"

kubectl create secret generic own --namespace "$space" \
  --from-literal=DATABASE_URL=postgres://polder:polder@postgres:5432/polder \
  --from-literal=GITHUB_CLIENT_ID=fake --from-literal=GITHUB_CLIENT_SECRET=fake
helm upgrade polder "$chart" --namespace "$space" --wait --timeout 3m --reset-values \
  --set publicUrl="$url" --set existingSecret=own
fetch /health | grep -q '"status":"ok"'
echo "works with a secret of your own"

kubectl delete namespace "$space" --wait=false
