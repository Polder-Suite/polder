#!/usr/bin/env bash
# Starts every image without a database, which it must create, and checks that it is healthy,
# serves its screens and stops when asked.
# Usage: .github/check-images.sh [tag]
set -euo pipefail

tag="${1:-dev}"
run="polder-check-$$"
products=(on-call catalog work docs hub)

clean_up() {
  docker rm --force --volumes "$run-postgres" "${products[@]/#/$run-}" >/dev/null 2>&1 || true
  docker network rm "$run" >/dev/null 2>&1 || true
}
trap clean_up EXIT

wait_for() {
  for _ in $(seq 60); do
    if "$@" >/dev/null 2>&1; then return 0; fi
    sleep 0.5
  done
  echo "gave up waiting for: $*" >&2
  return 1
}

docker network create "$run" >/dev/null
docker run --detach --name "$run-postgres" --network "$run" \
  --env POSTGRES_USER=polder --env POSTGRES_PASSWORD=polder postgres:17-alpine >/dev/null
# Over TCP, because the temporary first-start server only uses the socket.
wait_for docker exec "$run-postgres" pg_isready -h 127.0.0.1 -U polder

# The same for Hub and every product.
secret="check-images-0123456789abcdef0123456789"

for product in "${products[@]}"; do
  database="polder_${product//-/_}"
  # Hub is checked with sign-up closed, so that the setup code is covered. It needs a GitHub
  # app to start, and nothing here logs in, so fake values do.
  extra=(--env OPEN_SIGN_UP=false --env GITHUB_CLIENT_ID=fake-client-id
    --env GITHUB_CLIENT_SECRET=fake-client-secret)
  if [ "$product" != hub ]; then
    extra=(--env HUB_URL="http://$run-hub:4100")
  fi
  docker run --detach --name "$run-$product" --network "$run" --publish 127.0.0.1::4100 \
    --env DATABASE_URL="postgres://polder:polder@$run-postgres:5432/$database" \
    --env SUITE_SECRET="$secret" \
    "${extra[@]}" \
    "ghcr.io/polder-suite/polder-$product:$tag" >/dev/null
done

for product in "${products[@]}"; do
  container="$run-$product"
  address="http://$(docker port "$container" 4100/tcp | head -n 1)"
  if ! wait_for curl --fail --silent --max-time 5 "$address/health" ||
    { [ "$product" = hub ] &&
      ! wait_for sh -c "docker logs '$container' 2>&1 | grep -q 'setup code'"; }; then
    docker logs "$container" >&2
    exit 1
  fi
  # The page names a script. Without the screens in the program there is none.
  page=$(curl --fail --silent --max-time 5 "$address/")
  script=$(grep -o '/assets/[^"]*\.js' <<<"$page" | head -n 1)
  curl --fail --silent --max-time 5 --output /dev/null "$address$script"

  docker stop --time 5 "$container" >/dev/null
  # 137 means that it did not react and was killed.
  code=$(docker inspect --format '{{.State.ExitCode}}' "$container")
  if [ "$code" = 137 ]; then
    echo "$product did not stop when asked" >&2
    exit 1
  fi
  echo "$product works"
done
