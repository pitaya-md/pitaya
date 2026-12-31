# Memory benchmark

Answers one question: does Pitaya's agent memory find the right answer for fewer tokens than reading
whole notes? It can say no. It calls no model and no service.

```bash
cargo run --release -p memory_bench                 # the tuning questions
cargo run --release -p memory_bench -- --misses     # which tuning questions each strategy fails
cargo run --release -p memory_bench -- --held-out   # the final check
```

A run takes some seconds in release and the same seed gives the same report. `--seed 8` changes the
notes around the answers.

## Held-out questions

`corpus/held-out.json` is more than a third of the questions, about facts that the tuning set never
asks about. Do not open it, and run it only to confirm a version you will not change because of the
result. After it has guided a change, it is a tuning set and new questions are needed.

## Adding a strategy

Implement `Strategy` in `src/strategy/` and add it to `strategy::all`. The first one there is what the
others are held against.

- `ask` gets the question and a budget, and returns the calls an agent makes. `Reply::text` is all that
  the agent reads, warnings and headers included, because that is what it pays for.
- Each `Passage` says which note and lines a part of that text comes from. An answer counts only when
  its words are in a passage from the right line, inside the budget.
- `keep_asking` returns the calls of an agent that goes on until it has the answer. Override it when a
  larger budget sends the same text again.

## The corpus

| Path | Holds |
| --- | --- |
| `corpus/vault/` | hand-written memories and notes of invented projects and people, in both languages |
| `corpus/tuning.json`, `corpus/held-out.json` | questions, the lines that answer them and the lines that are out of date |
| `corpus/distractors.json` | templates for the notes around them, for vaults of 100, 600 and 3,000 notes |
| `corpus/token-reference.json` | notes with their real count in two public tokenizers, to check the estimate |

A line is named by a piece of its text that appears once in the note. In `answers` every entry is
needed, and any line of an entry will do. A `<!-- filler en 4 -->` line becomes four invented sections.
Tests check that questions are of the kind they claim.
