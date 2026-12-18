# Tendabike — Admin Guide

Setup and operations for running a Tendabike instance: the instance-level
configuration first, then the per-provider setup.

## Instance setup

Tendabike is a single backend binary that serves the API and the built
frontend. Its configuration lives in YAML files under `config/` — the
environment is not read for configuration.

- **Selecting the file**: the `--config <path>` (or `--config=<path>`)
  argument, then the `TB_CONFIG` variable, then the default
  `config/config.yaml` (the committed production template).
- **Secrets**: a config file's sibling `<stem>.secrets.yaml` overrides any
  key in it (`config/dev.yaml` ← `config/dev.secrets.yaml`). The secrets
  files are gitignored; `config/secrets.example.yaml` is the committed
  template of which keys they carry.
- **Production guard**: a `dev.yaml` whose resolved `DATABASE_URL` matches
  the production template's refuses to start — dev never runs against
  production data.

| Key | Required | Notes |
|---|---|---|
| `DOMAINNAME` | no | The instance's public domain, with port where relevant (e.g. `tendabike.example.com`, `localhost:8000`). Both providers' redirect and webhook URLs are derived from it: `https://<DOMAINNAME>/strava/token` and `https://<DOMAINNAME>/icu/token` (redirects), `https://<DOMAINNAME>/strava/callback` and `https://<DOMAINNAME>/icu/callback` (webhooks) — `http` when the host is `localhost` or `127.0.0.1`. Defaults to the local-dev URLs (`http://localhost:8000/…`). The redirect URIs registered with the providers need to be set to these. |
| `DATABASE_URL` | no | PostgreSQL connection string. Defaults to `postgres://localhost/tendabike`. Apply migrations with `cargo sqlx migrate run` (from `backend/sqlx/`). |
| `BIND_ADDR` | no | Listen address. Defaults to `127.0.0.1:8000` — set a public address (behind your TLS terminator) for a real deployment. |
| `STATIC_WWW` | no | Directory the frontend is served from. Defaults to `frontend/build` — build the frontend first (`npm run build` from `frontend/`). |
| `CSRF_SECRET` | no | |
| `RUST_LOG` | no | The instance's tracing filter; a `RUST_LOG` environment variable wins. Defaults to `debug`. |

The provider credentials below are additional and optional: a provider is
enabled iff its client id is set. An instance without any runs offline — no
activity sync, and the frontend shows the offline message instead of the
provider cards.

## Provider setup

Each provider needs its own app registration, config keys, and webhook
configuration. The guides cover registration, configuration, how the
webhook flow works, and troubleshooting:

- [Strava provider](strava-provider.md)
- [intervals.icu provider](icu-provider.md)
