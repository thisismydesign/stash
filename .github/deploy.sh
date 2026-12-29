#!/usr/bin/env bash
set -euo pipefail
umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 3 https://github.com/cloudflare/cloudflared/releases/download/2026.12.2/cloudflared-linux-amd64 -o "$work/cloudflared"
echo "758796d8fdea3c095a6899865e50a7a80b99d12d63a6e0e881ac14dcb1da51c2  $work/cloudflared" | sha256sum -c -
chmod 700 "$work/cloudflared"
printf '%s\n' "${UMBER_DEPLOY_KEY:?}" > "$work/key"
printf '%s\n' "${UMBER_KNOWN_HOSTS:?}" > "$work/known_hosts"
host=${UMBER_KNOWN_HOSTS%% *}
[[ $host =~ ^[a-z0-9.-]+$ ]]
ssh -T -i "$work/key" -o BatchMode=yes -o StrictHostKeyChecking=yes \
  -o "UserKnownHostsFile=$work/known_hosts" -o "ProxyCommand=$work/cloudflared access ssh --hostname %h" "root@$host"
curl -fsS --retry 4 "$VITE_SUPABASE_URL/functions/v1/stash/agent" -o "$work/agent"
grep -Fq "$VITE_SUPABASE_URL/functions/v1/stash/openapi.json" "$work/agent"
