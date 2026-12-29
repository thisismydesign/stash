#!/usr/bin/env bash
set -euo pipefail
umask 077
release=$(realpath "${1:?usage: server/test.sh <release directory>}")
cd "$(dirname "$0")/.."
unset E2E_BASE_URL
db="" pid=""
storage=$(mktemp -d)
cleanup() {
  if [[ -n ${pid:-} ]]; then
    kill "$pid" || true
    wait "$pid" || true
  fi
  if [[ -n ${db:-} ]]; then docker rm -f "$db" >/dev/null; fi
  rm -rf "$storage"
}
trap cleanup EXIT
POSTGRES_PASSWORD=$(openssl rand -hex 24)
export POSTGRES_PASSWORD
db=$(docker run --rm -d -p 127.0.0.1::5432 -e POSTGRES_PASSWORD postgres:17 -c wal_level=logical)
port=$(docker port "$db" 5432/tcp | cut -d: -f2)
for _ in {1..40}; do
  docker exec "$db" pg_isready -h 127.0.0.1 -U postgres >/dev/null 2>&1 && break
  sleep 1
done
export ADMIN_DATABASE_URL="postgres://postgres:$POSTGRES_PASSWORD@127.0.0.1:$port/postgres"
export DATABASE_URL="postgres://authenticator:$POSTGRES_PASSWORD@127.0.0.1:$port/postgres"
while IFS='=' read -r name value; do
  export "$name=$value"
done < <("$release/umber" keys)
export UMBER_LISTEN=127.0.0.1:18471 UMBER_PUBLIC_URL=http://127.0.0.1:18471
export UMBER_SITE_URL=http://localhost:4199 UMBER_STORAGE_DIR="$storage" UMBER_AUTH_RATE_LIMIT=0
"$release/umber" migrate "$release/migrations"
echo "alter role authenticator password '$POSTGRES_PASSWORD'" | docker exec -i "$db" psql -U postgres -v ON_ERROR_STOP=1
"$release/server" >"$storage/server.log" 2>&1 &
pid=$!
for _ in {1..20}; do
  kill -0 "$pid"
  curl -fsS "$UMBER_PUBLIC_URL/healthz" >/dev/null 2>&1 && break
  sleep 1
done
kill -0 "$pid"
curl -fsS "$UMBER_PUBLIC_URL/healthz"
export VITE_UMBER_PICTURES=true
export SUPABASE_URL="$UMBER_PUBLIC_URL" VITE_SUPABASE_URL="$UMBER_PUBLIC_URL"
export VITE_SUPABASE_KEY="$UMBER_PUBLISHABLE_KEYS" SUPABASE_SECRET_KEY="$UMBER_SECRET_KEYS"
pnpm exec playwright test --workers=4 --reporter=list
