# Technical overview

Purpose: the stack and the principles every change MUST respect. Intent, not implementation.

## Stack

- App: React + Mantine via Vite, static assets on Cloudflare Workers. Addresses are paths (`/b/<id>`, `/s/<token>`); the host serves the app for any path that is not a file.
- The live backend runs Umber, PostgreSQL and the Rust handlers in [umber-vm](https://github.com/thisismydesign/umber-vm). Cloudflare Tunnel publishes the API. The [Supabase deployment](deploy.md#supabase) uses the same migrations and agent documentation.
- Data: the owner's boards, written by them in the app or by their agent through the REST API.

## Model

- A board is one row: `title`, `kind`, `content`, `description`, `columns`, `tags`, `pinned`, `archived_at`, `share_token`, `image`.
- `image` is the board's picture: an `https://` link, or the path of a file in the private `images` bucket under the owner's folder. A check constraint allows nothing else, so no row can point at another owner's file. Files are served by signed URL only: the owner's session mints its own, and the stash function's `/image?token=` mints one for a shared board's readers, so a file is reachable while its board is shared and for at most an hour after.
- Umber stores two private files per upload. Tiles use a thumbnail up to 720 × 480. The open board and its readers use the full image. Stash keeps the original when WebP would grow the file, reduce resolution or lose animation.
- The tab reuses signed URLs for up to 55 minutes. The Worker caches only a successful image response under the exact signed URL, including the token. Both caches expire by the deadline Umber returns. Share-token redirects stay uncached.
- A shared board is one whose `share_token` is set; the link `/s/<token>` shows it read-only to anyone. The database mints the token (`share_board`) and clears it (`unshare_board`); `shared_board(token)` is the only anonymous read, so nothing lists shared boards.
- Shared boards stay out of search and AI indexes: `/s/*` answers with a `noindex` header, `robots.txt` keeps training crawlers off it, and the page sends no referrer. The home page stays indexable. The price is that the host sees every token in its request paths, so request logs are sensitive.
- `content` is the whole board as text: Markdown for `todo` and `markdown`, a document for `html`. One text column keeps every kind readable and writable by an agent with a single request.
- A `table` is the exception: records, such as the transactions behind a tax return. Its `columns` (JSON on the board: `key`, `name`, `type`, and `options` or `decimals`) say what a row holds; the rows are rows of `rows`, one `data` object each, keyed by column key. An agent files one record with one request, and a person editing a cell cannot overwrite a record the agent added meanwhile, as rewriting one text would. A row's change touches the board, so the table sorts as recent. Cells stay JSON rather than one Postgres table per board: PostgREST filters and sorts on them (`data->>key`, `data->key` for numbers), one GIN index would cover every key, and the schema stays in migrations.
- Column types are the app's, not Postgres's: `text`, `number`, `date`, `checkbox`, `select`, `url`. A type says what a cell means and how it reads (a choice has options, a number its decimals), which a database type does not. The database enforces them for every writer: `valid_columns` checks the list, `cell_error` checks a row against it on write and the rows against a changed list, a dropped column takes its cells with it, a type cannot change while rows hold the old one, and a table with rows stays a table. `shared/tables.ts` mirrors the rules for the app and reads what the database vouched for.
- A table shared by link shows its rows too: `shared_rows(token)` is their only anonymous read, as `shared_board(token)` is the board's.
- A visitor who is not signed in sees the example boards from `app/src/lib/demo`, kept in memory; the dev account starts with the same ones.
- `todo` and `markdown` boards are edited rendered, as they read, or as source. The formatted editor rewrites the Markdown it saves; it says so when the board holds something it cannot show, such as raw HTML, and the source editor keeps it as is.
- `kind` chooses the renderer. `todo` renders task items as live checkboxes; ticking one moves it under a `## Done` heading, unticking brings it back. A `# ` heading starts a tab, a list of its own with notes in Markdown; a tab done as a whole has its heading struck through (`# ~~Name~~`), sits after the open ones and shows under Done. The rules live in `app/src/lib/todo.ts` and the agent instructions, and MUST agree.
- The app shows `html` as *Page* and offers a new board as a page from a template (`app/src/lib/templates`, where `todo` is one of them) or as Markdown. Templates are the app's; an agent writes any page it likes. `kind` stays the contract.

## Principles

### Security first

- Multi-tenant by construction: `owner` column + RLS on every user table. Policies enforce isolation, not application code.
- Secrets never reach the browser. Agent keys are hashed before they are stored; the function reads hashes only.
- HTML boards render in a sandboxed iframe with no access to the app's origin.
- Public endpoints are rate-limited per address. `shared_board` is the exception: its token has 122 random bits, and a throttle would cost the round trip it saves.

### Lean on Supabase

- Auth, PostgREST, RLS and generated OpenAPI before custom code.
- Edge Functions only for what those cannot do: agent docs, sign-up, key exchange and signing a shared board's picture. Auth's own sign-up stays off so the function's throttle covers every new account, and an agent can make one without a password of its own.

### One contract between app and backend

- `app/` and `supabase/functions/` never import each other. What both must agree on lives once in `shared/`: the rows, the values the schema constrains, the agent-key protocol.
- `shared/` holds only that contract. It imports nothing, so it runs in the browser, Deno and Node alike.
- Tooling (`supabase/seed/`, `tests/`, `e2e/`) may import any side.

### Mobile-first

### Agent-first

- Everything a person can do, an agent MUST be able to do via the API.
- Capabilities ship with their API and docs.
