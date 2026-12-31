---
id: 295dba05-cba5-5abe-a37a-52aedea447f9
memory: fact
status: active
project: lanterna
agent: claude-code
created: 2026-09-01T11:17:00Z
---

# Lanterna API limits

The public API of Lanterna allows 120 requests a minute for each bakery. Past that it answers 429 with a `Retry-After` header.

The kitchen screen has its own key without a limit.
