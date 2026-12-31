---
id: 89c09af6-ce0c-5a43-ab7e-3bde5efc65b6
memory: decision
status: active
project: lanterna
agent: claude-code
created: 2026-08-02T13:28:00Z
supersedes:
  - "[[Lanterna sends orders through RabbitMQ]]"
---

# Lanterna sends orders through a Postgres table

New orders wait in the `outbox` table of Postgres and a worker reads it every two seconds.

RabbitMQ was one more service to run for a few hundred messages a day.
