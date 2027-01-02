---
database:
  version: 1
  views:
    - {id: board, type: board, name: Board, group: status, columns: [subject, due]}
    - {id: calendar, type: calendar, name: Calendar, date: due}
    - {id: table, type: table, name: Table, columns: [status, subject, due], sort: [{key: due, dir: asc}]}
---
Everything that has to be handed in this term.
