# @pitaya/properties

- Only reads and edits the text of a note: the YAML frontmatter (`frontmatter.ts`) and the inline tags
  (`tags.ts`). The types of properties, the schema of the vault, their values and the databases are in
  the crate `properties`. Add nothing about them here.
- `@pitaya/properties/frontmatter` is the only YAML frontmatter parser of the TypeScript code.
- Preserve unknown YAML keys, comments, ordering, scalar types, and line endings when a value changes.
- `extractFrontmatterBody` finds the body also under malformed YAML, so a person can go on writing.
