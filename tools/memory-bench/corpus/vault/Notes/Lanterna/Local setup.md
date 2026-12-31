# Local setup

Install the toolchain, then clone the repository and copy `.env.example` to `.env`.

## Services

- `just db-up` starts Postgres for the tests, and it answers on 5439.
- `just mail-up` starts the fake mail server, with its inbox on 8025.
- `just web` serves the shop front on 4173 and reloads on save.

## Common problems

When migrations fail with a lock error, stop the web process first. It holds a connection while it
watches for changes.

If photos do not load, the object store is not running. It has no recipe yet, so start it by hand with
`docker compose up objects`.
