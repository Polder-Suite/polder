#!/usr/bin/env bash
# Starts every image without a database, which it must create, and checks that it is healthy,
# serves its screens and stops when asked. The image that runs every product is checked too.
# Usage: .github/check-images.sh [tag]
set -euo pipefail

tag="${1:-dev}"
run="polder-check-$$"
products=(on-call catalog work docs hub)

clean_up() {
  docker rm --force --volumes "$run-postgres" "$run-suite-postgres" "$run-suite" "$run-setup" \
    "${products[@]/#/$run-}" >/dev/null 2>&1 || true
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

start_postgres() {
  docker run --detach --name "$1" --network "$run" \
    --env POSTGRES_USER=polder --env POSTGRES_PASSWORD=polder postgres:17-alpine >/dev/null
  # Over TCP, because the temporary first-start server only uses the socket.
  wait_for docker exec "$1" pg_isready -h 127.0.0.1 -U polder
}

address_of() {
  echo "http://$(docker port "$1" 4100/tcp | head -n 1)"
}

fetch() {
  curl --fail --silent --max-time 5 "$@"
}

# The page at $1$2 names a script and a style sheet, which names the fonts. $1 is the
# address of the server.
check_screens() {
  local page script style font
  page=$(fetch "$1$2")
  script=$(grep -o '"[^"]*/assets/[^"]*\.js"' <<<"$page" | head -n 1 | tr -d '"')
  fetch --output /dev/null "$1$script"
  style=$(grep -o '"[^"]*/assets/[^"]*\.css"' <<<"$page" | head -n 1 | tr -d '"')
  font=$(fetch "$1$style" | grep -o 'url([^)]*\.woff2)' | head -n 1)
  font=${font#url(}
  font=${font%)}
  # Next to the style sheet, or a path from the root.
  case "$font" in
    /*) fetch --output /dev/null "$1$font" ;;
    *) fetch --output /dev/null "$1${style%/*}/${font#./}" ;;
  esac
}

stop_politely() {
  docker stop --time 5 "$1" >/dev/null
  # 137 means that it did not react and was killed.
  if [ "$(docker inspect --format '{{.State.ExitCode}}' "$1")" = 137 ]; then
    echo "$1 did not stop when asked" >&2
    exit 1
  fi
}

docker network create "$run" >/dev/null
start_postgres "$run-postgres"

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
  address=$(address_of "$container")
  if ! wait_for fetch "$address/health" ||
    { [ "$product" = hub ] &&
      ! wait_for sh -c "docker logs '$container' 2>&1 | grep -q 'setup code'"; }; then
    docker logs "$container" >&2
    exit 1
  fi
  # Without the screens in the program there is no script.
  check_screens "$address" /
  stop_politely "$container"
  echo "$product works"
done

# Without a sign-in provider the suite explains how to set one, and needs no database.
docker run --detach --name "$run-setup" --publish 127.0.0.1::4100 \
  --env DATABASE_URL="postgres://polder:polder@nowhere.invalid:5432/polder" \
  --env PUBLIC_URL="https://app.invalid" \
  "ghcr.io/polder-suite/polder-suite:$tag" >/dev/null
address=$(address_of "$run-setup")
if ! wait_for fetch "$address/health" ||
  ! curl --silent --max-time 5 "$address/?login=github&step=2" | grep -q 'https://app.invalid/github'; then
  docker logs "$run-setup" >&2
  exit 1
fi
stop_politely "$run-setup"
echo "setup page works"

# Every product in one program, on an empty Postgres of its own. Its public address does
# not exist, so starting to sign in only works when the call to Hub stays in the program.
start_postgres "$run-suite-postgres"
public_url="https://app.invalid"
docker run --detach --name "$run-suite" --network "$run" --publish 127.0.0.1::4100 \
  --env DATABASE_URL="postgres://polder:polder@$run-suite-postgres:5432/polder" \
  --env PUBLIC_URL="$public_url" --env OPEN_SIGN_UP=false \
  --env GITHUB_CLIENT_ID=fake-client-id --env GITHUB_CLIENT_SECRET=fake-client-secret \
  "ghcr.io/polder-suite/polder-suite:$tag" >/dev/null
address=$(address_of "$run-suite")
if ! wait_for fetch "$address/health" ||
  ! wait_for sh -c "docker logs '$run-suite' 2>&1 | grep -q 'setup code'"; then
  docker logs "$run-suite" >&2
  exit 1
fi
check_screens "$address" /
for product in on-call catalog work docs; do
  check_screens "$address" "/$product/"
  # A page deep in the product.
  check_screens "$address" "/$product/a/b"
  code=$(curl --silent --max-time 5 --output /dev/null --write-out '%{http_code}' \
    "$address/$product/v1/session")
  [ "$code" = 401 ]
  started=$(fetch --request POST --header 'Sec-Fetch-Site: same-origin' \
    --header 'Content-Type: application/json' --data '{}' "$address/$product/v1/hub/sign-in")
  grep -q "\"$public_url/authorize?" <<<"$started"
done
docker exec "$run-suite" polder on-call token acme service check events:write >/dev/null
stop_politely "$run-suite"
echo "suite works"
