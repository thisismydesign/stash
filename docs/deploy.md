# Deploy your own

Stash can run on Umber or Supabase. Each deployment has its own frontend, API and database.

## Umber

The Rust server includes Umber and the Stash routes under `/functions/v1/stash`. Node 24 builds the agent instructions and OpenAPI document from the same templates used by Supabase. The VM runs neither Node nor Deno.

Build on x86-64 Linux with Rust and Node 24. Use a new directory for each release.

```sh
server/release.sh /tmp/stash-release
```

Run the browser tests with Docker, pnpm and Playwright installed. They start a disposable PostgreSQL 17 database and use ports 18471 and 4199.

```sh
pnpm install --frozen-lockfile
server/test.sh /tmp/stash-release
```

On the host, create a project with [umber-vm](https://github.com/thisismydesign/umber-vm) and deploy the release. For example, with the two repos side by side and a domain on Cloudflare, run these commands from the Stash repo.

```sh
UMBER_PUBLIC_URL=https://api.example.com ../umber-vm/host/create-vm.sh stash https://stash.example.com 2 1GiB 10GiB
../umber-vm/host/deploy.sh stash /tmp/stash-release
```

Point a Cloudflare Tunnel at `http://127.0.0.1:8000` in the VM. Use that API's public URL for `VITE_SUPABASE_URL` and the Worker variable `SUPABASE_URL`. Use its publishable key for `VITE_SUPABASE_KEY`. Leave Auth sign-up disabled. The Stash signup route creates confirmed accounts and limits requests by address.

For a preview, use a separate hostname and Worker or serve the built site through a second tunnel route. A copy of Stash needs both the database and the files in its private `images` bucket. Reconcile changes made since the copy before switching the live site.

## Supabase

1. Fill in `.env` from `.env.example`.
2. `pnpm run supabase:deploy` applies the migrations and deploys the function.
3. Auth settings SHOULD match `[auth]` in `supabase/config.toml`: sign-ups off (the function creates accounts), email provider on, minimum password length 8. Stash sends no email.
4. Sign up in the app, or have your agent do it. Auth's own sign-up stays off: the function creates accounts, so its throttle covers them.

### Self-hosted

The instance is a VM made with [supabase-vm](https://github.com/thisismydesign/supabase-vm): the official self-hosting bundle, reachable at `https://<vm>.<tailnet>.ts.net` over Tailscale Funnel, Postgres and SSH on the tailnet only. The values for `.env` are in `/opt/supabase/.env` inside the VM; `SUPABASE_DB_URL` selects this path. The bundle has no functions API, so the function's files are synced to `/opt/supabase/volumes/functions/` and its runtime restarted. The function MUST get `SITE_URL` (the web app) from the VM's compose file, next to `SUPABASE_PUBLIC_URL` and the keys the bundle already passes it; `docker compose up -d` applies that, a restart does not. Pictures live on the VM's disk under `/opt/supabase/volumes/storage`, not in Postgres: a backup of the database alone loses them, and deleting a user drops their boards but not their files, which stay under the user's folder in the `images` bucket until removed.

### Hosted

`supabase link --project-ref <ref>` once, leave `SUPABASE_DB_URL` and `STASH_VM_SSH_KEY_FILE` empty, and set the function's secret: `supabase secrets set STASH_SITE_URL=<site>`.

## Cloudflare

`pnpm run deploy`. The site is `https://<name>.<subdomain>.workers.dev`, where `<name>` is `name` in `app/wrangler.jsonc`.

Optional: add a Custom Domain to the Worker in the Cloudflare dashboard (Settings, Domains & Routes). It is account state, not config, so later deploys keep it.

## CI

Every push builds the Rust server and runs the browser suite against a disposable PostgreSQL database. On `main`, the workflow deploys the site to Cloudflare Workers and runs the public smoke tests.

Set the repository variables `UMBER_API_URL`, `UMBER_PUBLISHABLE_KEY`, `PRODUCTION_URL` and `CLOUDFLARE_ACCOUNT_ID`, and the secret `CLOUDFLARE_API_TOKEN`.

For manual backend releases, set `UMBER_DEPLOYED_COMMIT` to the full commit you deployed. CI stops before publishing the site if the backend sources or migrations differ. Update the variable after a backend deploy and push again.

For automatic backend releases, protect the VM's SSH hostname with Cloudflare Access and verify the application's audience in the tunnel. Set the secrets `TUNNEL_SERVICE_TOKEN_ID`, `TUNNEL_SERVICE_TOKEN_SECRET` and `UMBER_DEPLOY_KEY` (the VM's deploy-only private key). Set `UMBER_KNOWN_HOSTS` to the SSH hostname and the VM's verified public host key on one line. This enables deployment of the tested release before the site.

### Board pictures on Umber

Set `VITE_UMBER_PICTURES=true` when building the app with the Stash Worker. CI sets it. The API's site URL MUST point to that Worker. No Cloudflare Cache Rule or new secret is needed.

For older uploads, run `server convert-pictures` once with the server's normal configuration. Each board switches only after both objects are saved and the source still matches. It retains its edit time. The command skips links and converted boards. Original objects remain private for recovery.
