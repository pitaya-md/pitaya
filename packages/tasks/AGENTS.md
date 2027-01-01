# AGENTS.md - @pitaya/tasks

`@pitaya/tasks` holds what the editor of the phone still needs to check off a task in its own text.
Everything else about tasks (lists, quick add, forms, reminders) is in the crate `tasks`, which the
phone calls through `pitaya-core`. Nothing new goes here: this package ends with that editor.

- It has to write a line as `markdown::toggle_task` does, so change both together.
- A repeating task moves its due date to the first occurrence after today (`when done` counts from
  today) instead of being checked off. `applyTaskPatch` edits only the changed tokens in place.
- It stays free of React, DOM, Node, and platform imports. Dates are local `YYYY-MM-DD`.
