# Local dev stack

Recipe for a full local stack (Postgres + backend + Vite dev server) for
real-browser verification with Playwright. Everything is throwaway: nothing
is written into the repo, and no real provider credentials are needed.

First run per checkout: `npm install` from the repo root (the workspace root)
— step 5's dev server needs the installed workspace.

## Steps

1. **Reset the database.** From `backend/sqlx/`:

   ```bash
   DATABASE_URL=postgres://tendabike@localhost/tendabike_dev cargo sqlx database reset -y
   ```

   Drops and recreates the database and applies all migrations. Use a
   dedicated dev database: the `tendabike` database behind `DATABASE_URL`
   may carry a migration history that diverges from the checkout, and the
   reset is what wipes it. The `-y` is required in a non-interactive shell
   — without it, sqlx prompts for confirmation and fails. Done when: the
   last line reads `Applied …`.

2. **Populate the dev database.** From the repo root:

   ```bash
   DATABASE_URL=postgres://tendabike@localhost/tendabike_dev cargo run -p tb_sqlx --bin db-populate
   ```

   Loads the canonical fixture (the dev user, id 1, with the workshop's data
   and the `strava_users` row that makes the provider resolve) into the
   database — the step 1 reset is what makes it an empty database. The load
   is not conflict-safe, so a re-run over a populated database fails loudly
   (reset first). Done when: it reports the fixture loaded.

3. **Build the backend with the dev feature.** From the repo root:
   `cargo build --features dev`. The binary is `target/debug/tendabike` — the
   Cargo workspace root is the repo root, not `backend/`. The `dev` feature
   compiles the `GET /dev/login` route (the offline dev login, step 6) and
   forces the provider layer's enabled set empty — the dev build runs
   offline unconditionally.

4. **Run the backend** (in the background). Provider credentials are
   optional — the dev build runs offline unconditionally (configured
   credentials are ignored, named in a startup warning):

   ```bash
   mkdir -p /tmp/www
   DATABASE_URL=postgres://tendabike@localhost/tendabike_dev \
   STATIC_WWW=/tmp/www \
   ./target/debug/tendabike
   ```

   The instance runs offline — `/api/providers` returns `[]` and the
   frontend shows the offline banner. That is the state the dev login
   needs. `STATIC_WWW` may be any existing directory; Vite serves the
   frontend. Done when: `curl -s localhost:8000/api/providers` returns `[]`.

5. **Run the dev server** (in the background). From the repo root:
   `npm run dev`. Vite proxies `/api`, `/strava`, `/icu`, `/source`, and
   `/dev` to `:8000`. Its log floods with paraglide HMR reload lines — grep
   for
   `ready` and `error` rather than reading it. To reach the dev server from
   outside the container, set `HOST=0.0.0.0` (it defaults to `127.0.0.1`).
   Done when: `curl -s localhost:5173/about` returns 200.

6. **Authenticate via the dev login.** `GET /dev/login` mints a session for
   the dev user (id 1) and redirects to `/`. The dev user and its data
   exist because of step 2 (the `db-populate` prep step) — on an
   unpopulated database the route is a `409` whose body names the command.
   In a browser, visit `http://localhost:5173/dev/login` (the Vite proxy
   forwards it to the backend). In Playwright, `page.goto(BASE +
"/dev/login")` — the `Set-Cookie` + redirect handle the session, no
   manual cookie (a Playwright setup script should run the step 2
   `db-populate` command first). Append `?admin=1` for an admin session.
   Done
   when: `curl -s -c /tmp/cj localhost:5173/dev/login` follows to `/` and
   `curl -s -b /tmp/cj localhost:5173/api/user` returns the dev user.

   **Seeding via the API:** write routes nest per entity in
   `backend/axum/src/domain/*.rs`; several routers share one prefix, so the
   path is not the module name — attach is `POST /api/part/attach`, not
   `/api/attachment/attach`. Paths carry no trailing slash (the slash
   variant 405s).

7. **Drive it with Playwright.** Playwright is installed globally
   (`/usr/lib/node_modules`), which ESM scripts outside the repo cannot
   resolve. Symlink it next to the script, then run the script with
   `import { chromium } from "playwright"`:

   ```bash
   ln -s /usr/lib/node_modules ./node_modules
   node script.mjs
   ```

   Check `page.on("console")` / `page.on("pageerror")` for the condition
   under test. Anonymous sessions log expected 401s (the app probes
   `/api/user` to detect them) — judge new errors, not their count.

## Teardown

Kill the backend by the pid listening on `:8000` (`ss -ltnp | grep 8000`)
— a `pkill -f` on the binary path also matches the shell that runs it.
The Vite server's process line does not contain "vite dev" — kill the pid
listening on `:5173` (`ss -ltnp | grep 5173`). Done when: both ports
refuse connections.
