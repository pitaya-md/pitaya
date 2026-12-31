---
id: 7493f9b9-a757-5d80-b457-1b0ef9e360fa
memory: fact
status: active
project: lanterna
agent: claude-code
created: 2026-09-01T10:07:00Z
---

# Lanterna test database port

The Lanterna test database listens on port 5439, because 5432 is taken by the local install.

Run `just db-up` before the integration tests.
