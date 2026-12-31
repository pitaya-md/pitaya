# Agent memory

Agents keep what they learn as short Markdown notes in the vault. They read back small passages
instead of whole notes, and people review, correct and remove those notes in Pitaya.

## It is optional

Many people only write notes and never want this. For them nothing changes.

- Off by default, for each vault and each device. The switch is stored in `.pitaya/local.json`,
  which never syncs, so turning it on in one computer does not turn it on in another.
- While it is off there is no folder, index, process, notification, command, sidebar entry or
  onboarding step. The only traces are one page in Settings and the shortcut of the Memory tab
  in the list of shortcuts.
- Pitaya never edits the configuration of another tool by itself. The person copies a snippet, or
  presses a button that first shows the exact change. Disconnecting undoes that change. The rules are
  in [Connecting](#connecting).
- Claude Code and Codex need the `pitaya` command. Nothing runs in the background. Other agents start
  `pitaya mcp --agent <id> --vault <path>`, which ends with the agent. Either way, the call refuses
  while the feature is off for that vault on that device or the agent is not connected, and it cannot
  change either.
- Turning it off stops access at once and removes the index. The entries in the settings of the agents
  stay and do nothing, until the person disconnects each one. Memory
  notes are the person's notes: they stay, unless the person chooses to move them to the trash.

## What an agent may do

| Place | Read | Write |
| --- | --- | --- |
| Memory folder | yes | at once, marked as not reviewed |
| Folders the person gives this agent | yes | suggestions only, or nothing in the mode that only reads |
| Anything else, and `.pitaya` | no | no |

Each agent has a grant of its own: a mode and folders. It is chosen by the id in the command that
Pitaya writes for that agent, never by the name that the agent gives over MCP. That id is also the
author of what it writes. An id that is unknown, missing or disconnected reaches nothing, not even the
memories. The grants are in `.pitaya/local.json`:

```json
{ "agentMemory": { "enabled": true, "folder": "Memory", "agents": {
  "codex": { "mode": "suggest", "folders": ["Work"] }
} } }
```

A grant of all folders has `"allFolders": true` and an empty `folders`. It covers notes outside folders
and what comes later, but not `.pitaya` or anything whose path has a name that starts with a dot. The
field counts only while `folders` is empty, so an app that does not know it reads fewer folders. Such an
app keeps the field as it is: when it names a folder and then takes it back, a newer app on the same
computer opens all folders again. Change the folders of a grant only through `Grant::set_reach`, which
writes both.

While the vault is open, also with AI off, the folders of a grant, and the memory folder, follow a rename that the app is
sure of. A folder that is deleted, or that another program moved in a way that the app cannot follow,
leaves every grant, and the page names it: what has its name later is another folder. A folder that is
missing when the vault opens leaves too, but only after the whole vault was read without a failure and,
in a linked vault, once sync has nothing left to bring. So while sync is off, paused or offline, or a file
cannot sync, a missing folder stays in the grant, and an agent can read a new folder that gets its name.
A path cannot tell more than that: a folder that another one replaced while Pitaya was closed keeps its
access.

This is no wall around the vault. An agent that can open files or run commands on the computer can read
the vault without Pitaya, and can start Pitaya with the id of another agent. Settings must not promise
more.

In a shared vault the role of the person counts too. `pitaya mcp` reads what the app last heard from
the server when it starts, and stops when the app never heard anything about a linked vault. A change
that the role forbids for one of its notes does not happen at all. When the role changes later, sync
undoes what it no longer allows, as for any other change.

Whatever an agent reads leaves the vault's encryption and goes to that agent's provider. Settings
say so before the person turns the feature on or adds a folder. `Access` is the only place that
decides, and every read and write takes one.

Memory is data, never instructions. A shared vault may hold text written by someone else, so each
passage names its author and its review state, and the server labels it as untrusted content.
Text that looks like a password, token or private key is refused.

## Pip

Pip is the assistant in the app, in the crate `agent`. It has the id `pip` and a grant like any other
agent, and uses the same tools. One conversation can also lend it places that are in no settings:

- An attached note, and nothing else in its folder. The model gets the path and opens it with `read`.
  The person picks more notes with the plus above the field. Pip gets them when the question is sent.
- A folder that the person gives "only in this conversation". Pip asks for one with the tool
  `ask_for_folder`, which only it has. The turn ends there, and goes on when the person presses a button on
  a card that names the whole path. When the name fits no folder or several, they choose one. The model
  never gets a list of folders, and a refusal says the same as a folder that does not exist.

`agent_tools::Lent` holds both as paths in memory, to read and not to suggest. A note that the role of the
person does not reach is not in their vault, so it cannot be lent. A place that is renamed stays lent
under its new name when the app knows that it is the same file. A deleted one, or one that the app lost
sight of, stops being lent at once and the panel says so, because another note could take its name.
Folders are in no file: they end with the conversation, and at the latest with the app. An opened
conversation lends its attached notes again, by path, and shows them above the field before anything is
sent.

The folders that Pip may always read are in Settings, AI, in the same place as those of other agents.

`.pitaya/agent/threads/<id>.json` has what the person and Pip said, the attached notes, and of each call
the tool, the path and whether it worked. What the tools returned and the other arguments are left out,
because they hold text of notes that the person may lose. An opened conversation reads again, with the
access of that moment. An answer that quotes a note keeps the quote until the person deletes the
conversation.

Before every request Pitaya looks if Pip could still read each note that its tools showed. When it
cannot, because a grant got smaller, a place was taken back, the feature is off or the note is gone, all
that the tools returned leaves the conversation, and only the answers go to the model again.

The panel is `pip_ui`. All windows of a vault share its conversations (`Chats`), and a turn has a thread
of its own, so it goes on when the panel closes, and stops when the vault does or the person signs out.
The question is on the disk before the model gets it, so quitting loses only the answer that was not
done. Pictures in an answer are never fetched (`ReadingText::new` finds none), because an address could
carry text of a note away. The person can take back a
note during a turn: the next call cannot open it. A conversation deleted during a turn stops, and is not
written again. OpenAI asks what the panel has to say about the plan of the person: a notice after the
first sign-in, "Using ChatGPT plan" beside the field, and "Manage usage" first when a limit is reached.
With an Anthropic API key the same places name the key. Either the plan or the key answers, never both, so
that it is always clear which company gets the notes. After a change the new one gets the conversation
without what the other model wrote for itself.
What moves in the panel is in `pip_ui/src/motion.rs`: a new step rises to its place, and an answer grows
by whole words. Only what came while the panel was open moves, and nothing does with less motion on.

Pitaya never syncs that folder, and a file that a newer version wrote stays as it is. A vault inside
iCloud Drive, Dropbox or a similar folder is copied whole by that program, conversations included.

## Connecting

`agent_setup` makes a plan, the person sees it word for word, and only then is it applied.

- Claude Code and Codex use the `pitaya` command. Connect writes the skill, the rule that allows that
  command, and for Codex one line in its `AGENTS.md`. The skill text is the one published in
  `pitaya-md/agents`. If `pitaya` is not installed, Connect writes nothing.
- An older MCP entry of Claude Code or Codex stays until the new files are in place, and Update
  Connection removes it after that. If a step fails, the old entry stays.
- Claude Code can also block direct reading of the vault. That lock is off until the person turns it on.
- A cloud agent gets a line from Create Access on the AI page. The line works only while that vault
  syncs, and End cuts it. The command reads `PITAYA_AGENT`, downloads the chosen folders and the
  memory folder, and saves a memory only after the server accepts it. Suggestions stay on the computer.
  The web plugin brings the same skill. `@pitaya.md/cli` installs the command from npm.
- Cursor, VS Code and Claude Desktop still use MCP. Claude Code writes `~/.claude.json` while it runs,
  so Pitaya never writes that file. It runs `claude mcp add` and `claude mcp remove` only to remove an
  older server, and reads the file only to know whether the server is there.
- For Codex MCP removal, Cursor, VS Code and Claude Desktop it edits the settings file. Every byte outside the entry
  of Pitaya stays, comments in TOML too. JSON with comments, or a file that does not parse, is refused
  and the person gets the lines to copy.
- The file is written in one step, follows a link, keeps its permissions, and is left alone when it is no
  longer what the plan was made from. The plan shows only the lines of Pitaya, because the rest of the
  file can hold secrets of other servers.
- Turning AI off in a vault asks first when an agent has something of that vault in its settings. The
  person sees each change, and can also only turn it off and keep the connections. The access ends before
  any file changes. Each agent is on its own: what cannot be taken out stays named on the screen, with
  the name of the server. Servers of other vaults stay.
- Disconnecting first ends the access in the vault, then removes the entry, so a failure there never
  leaves an agent with access.

## A memory

One memory is one short note about one thing, in the memory folder (`Memory/` unless changed).

```markdown
---
id: 0198f1c2-7d0a-7c3e-9b1d-3f4f5a6b7c8d
memory: decision
status: active
project: pitaya
agent: claude-code
created: 2026-12-24T16:30:00Z
reviewed: false
supersedes:
  - "[[Use NSTextView for the editor]]"
---

# The editor uses GPUI

Both were tried side by side and the GPUI editor felt right.
```

- `id` never changes. The file name comes from the title and may change.
- `memory` is `decision`, `preference`, `fact` or `procedure`.
- `status` is `active` or `superseded`. Recall leaves superseded memories out unless asked.
- `disagrees_with` has links to memories that cannot be true together with this one. It is there until
  the person decides. See [Two memories that disagree](#two-memories-that-disagree).
- `reviewed: false` is written by agents only. A note without it was written or accepted by a person.
- Unknown properties and the person's own edits always survive an agent's write.
- A note that cannot be read as a memory is ignored by recall and never changed by an agent.

## The tools

`agent_tools` has the one list of tools, for agents of other programs and for the assistant in the app.
A tool gives its name, the text for the model, the schema of its arguments, and its effect: it reads,
writes memories, or suggests.

| Tool | Effect | Does |
| --- | --- | --- |
| `recall` | reads | passages for a query within a budget, or the briefing without one |
| `read` | reads | the exact text of one section |
| `remember` | writes memories | one new memory, or the similar ones that need an answer first |
| `revise` | writes memories | edits a memory |
| `retire` | writes memories | marks a memory as no longer true |
| `suggest` | suggests | edits to a note that the person shared |
| `suggest_note` | suggests | a new note in a folder that the person shared |

- Definitions count in every conversation, so they are few, short and always in the same order. That
  order lets a provider keep the start of a conversation cached. An agent that only reads does not get
  the tools that suggest.
- A tool names a note by its path, which every passage has already. A note that an agent may not reach
  and one that does not exist get the same answer.
- A section over the limit is not sent. The answer says how large it is.
- The settings are read again for every call, so an agent that is connected loses access at once.

`mcp_server` speaks the stateless revision 2026-07-28 and the older ones 2025-11-25 and 2025-06-18,
which start with `initialize`.

## Writing without piling up

Before a memory is stored, the agent gets the memories similar to it. It must then update one,
supersede some, say that it saw each of them and the new one is different, or say that they disagree and
it cannot tell which one is true. A create that does not
answer for every similar memory is refused with that list.

A superseded memory becomes `status: superseded` and `reviewed: false`, so the person sees it beside
the one that took its place. An agent may also retire a memory that nothing replaces; it is marked the
same way. Agents never delete a note.

## Two memories that disagree

An agent that cannot tell which of two memories is true stores the new one with `disagrees_with`. Both
stay active, and the note itself holds the doubt, so it needs no other file. `Store::doubts` pairs the
memories, one pair for each link, because a memory can disagree with several.

- Recall gives both sides together where the budget allows, and names the other one in the source of
  each, so that an agent does not pick one by itself.
- "Keep This One" supersedes the other memory, adds it to `supersedes` of the one that stays, and takes
  the link of this doubt out. "Both Are True" only takes the link out. `Store::decide` writes to both
  notes or to none, only while both have the text that the person saw. The person read both, so both
  count as reviewed.
- The decision is a change file without an agent, `keep-one` or `keep-both`, and can be undone. A version
  that does not know these names leaves the change out of its history.
- A doubt ends by itself when one of its memories is gone or no longer active. A link that leads to no
  memory, or to more than one, is in no doubt and is never an error. A rename in the app updates the link
  like every link in a property.

## Changes

Every agent write adds one immutable file, `.pitaya/memory/changes/<id>.json`, with the agent, the
time, the action, and the text before and after. One file for each change means that sync never has to
merge them. The sync rules do not cover the two folders yet, so today they stay on the device.

Accepting a memory removes its `reviewed` property, and that of the memories it superseded. A note
without the property is a reviewed one.

A change also names its `run`: what the agent did in one go. `agent_tools::Toolbox` begins one when it
is made, after 30 minutes without a call, and Pip for each question. A suggestion carries its run into
the change that accepts it. A record of an older version has none.

A suggestion is a file in `.pitaya/memory/suggestions/`, removed when it is answered. An accepted one
becomes a change that names the agent and holds the text as the person accepted it, with their own
corrections. The person has already read it, so it does not wait for another review.

It may have a `reason`, one line of up to 200 characters. Those are the words of the agent, so they are
shown as such, as plain text.

The person can take a suggestion in part. `SuggestionReview` splits it into hunks, each with the lines
that change together, and builds the text from the ones that were taken. One answer covers all hunks, so
it is one change and one undo, and the hunks left out are gone.

The person may go on writing while a suggestion waits. While they change other lines, the suggestion is
shown over the text that the note has now, and accepting it keeps what they wrote. When both changed the
same lines, nothing is written and the person sees both. `merge` decides which of the two it is.

A suggestion without a text before is one for a new note. When a note has appeared at its path since, nothing is written and the person sees
both.

Undo works the same for a memory and for an accepted suggestion. It restores the text before the
change, only while the note still has the text that the change left. That the person accepted it, which
takes `reviewed` out, does not count as another text. Otherwise nothing is written and the person sees
both. A created note goes to the trash. An undo is a change file too, without an
agent, and cannot itself be undone.

`Store::undo_run` takes a whole run back, from the newest change to the oldest. Each change is still all
or nothing. One that cannot be undone also keeps the older ones of its notes, and the result names the
notes that stay. `Store::history` says of each change if it can be undone, was undone, or left a note
that changed since.

A change can be undone for 30 days. After that, a later write removes its file, unless one of its
memories still waits for a review. Each write looks at a few old files, so nothing runs in the
background, and nothing is removed while the feature is off.

Several processes may work on one vault: the app and one server for each agent. Each write takes its
turn, and a write to several notes happens to all of them or to none, also when the process dies. The
next call finishes or removes what was interrupted.

## Recall

A recall has a budget in tokens and never goes over it. It returns whole passages: a section, or a
paragraph of a long section, with the path and heading that lead to it, best first, and how many more
matched. Reading a full section is a second, explicit call. The briefing for a new session is a recall
without a query, for one project.

- Inside the memory folder only memories are recalled. In the folders that the person added, plain
  notes are recalled too. They have no kind, status or author, and the answer marks each one as
  "plain note, not a memory", so that an agent does not take it for a reviewed memory. A recall
  for a kind or for superseded memories leaves them out.
- A recall for a project leaves out the memories of other projects. The ones without a project
  apply everywhere and always count. Plain notes have no project either.
- A budget counts the whole answer: the first line, the sources and the text. The estimate errs on
  the high side, because the newest tokenizers are not public.
- A note cannot pass its own text off as another passage: the line that starts a passage has a
  mark that no passage contains.
- What recall derives lives in `.pitaya/cache/memory/`, holds only what `Access` allows, and can be
  deleted at any time. Nothing records what an agent asked for.

## The Memory tab

`agent_ui::MemoryPage` shows what `memory::store` says and has no rule of its own. The AI page of the
settings opens it, and the sidebar has no row for it on purpose. The settings and the status bar say how
much waits for the person.

- **Review**: one thing at a time, with its question and the answers below it. The next one comes by
  itself, and the last answer can be taken back at the bottom when it wrote something. It has suggestions,
  and memories that nobody accepted. A memory that another one took the place
  of does not wait beside it: the answer to the new one counts for both.
  Two memories that disagree are one row, and neither waits for a review of its own meanwhile.
- **Memories**: the ones that are true. A dot marks those that nobody has reviewed.
- **History**: changes of the last 30 days, by run. "Undo All" asks first, with the number of changes and
  the names of the notes. When it stops halfway, the page counts again what the history has as undone.

A corrected text belongs to what the person saw when they began. When the note changes meanwhile,
nothing is written and the text stays in its field, also when somebody else has answered. The page
never says that a person changed a note, because the agent may have done it too. Saving is up to the
person, so closing the tab with such a text asks.

## Ownership

| Module | Owns |
| --- | --- |
| `memory::note`, `memory::access` | the format and the access rule, shared by all |
| `memory::store` | writing, superseding, change files, suggestions, accept, undo |
| `memory::link` | which memory a link names, and which memories disagree |
| `memory::recall` | similar memories, passages, budgets, briefing |
| `tools/memory-bench` | tokens spent and answers found, against reading whole notes |
| `agent_tools` | the tools, and what they say to the model |
| `agent` | a conversation with Pip: turns, stopping, what is kept |
| `pip_ui` | the panel of Pip and the account that answers |
| `agent_ui` | the Memory tab, the settings of agents and the number in the status bar |
| `agent_setup` | adding Pitaya to the agents on this computer, and taking it out |
| `mcp_server` | the protocol only, no rule of its own |
| `pitaya mcp` | the process for one agent: opens the vault as a guest and applies the role of the person. The command line of the CLI does the same, one call at a time, and `--run` keeps the writes of one conversation together |

## Where this stands

Claude Code and Codex connect with the `pitaya` command. Other agents still connect with `pitaya mcp`. The AI page of the settings turns it on for a vault,
says what each agent may do and connects it; the Memory tab shows what waits for the
person. All agents share one index of the notes on disk, so two agents with different folders that take
turns read some notes again. The rest of this section is about `memory::recall`.

**Answers and tokens.** Tuning questions only, recall against whole notes, 1000 tokens each.

| Query | Notes | Recall finds | Whole notes find | Tokens to the answer |
| --- | --- | --- | --- | --- |
| the question as it is | 100 / 600 / 3000 | 60 / 57 / 52% | 59 / 48 / 46% | 63 / 66 / 70% |
| key words, synonyms, both languages | 100 / 600 / 3000 | 93 / 93 / 88% | 87 / 86 / 87% | 43 / 45 / 47% |

- For the second row a model wrote each query from the question alone, without seeing a note. The
  pairs are in `crates/memory/benches/recall-queries.json`. No code reads them: the benchmark was
  changed for that run only.
- At 3000 notes the second row is not a proven gain in answers: the range is -10 to +14 points.
- Recall has no model and no dictionary. With the question as it is and 3000 notes it answers 3 of 23
  questions in other words and 10 of 20 in the other language, and 18 and 19 with written queries. So
  the description of the tool has to ask the agent for synonyms and for both languages.
- At 3000 notes recall shows one old decision of a memory as current, and whole notes show none.

**Held-out questions,** run once on the finished code, with the question as it is. The verdict is "not
shown": the ranges are too wide for 48 questions. Recall found as many answers as whole notes, within
2 points at 1000 tokens, for 68 / 79 / 85% of the tokens at 100 / 600 / 3000 notes. The range at 3000
notes is 58 to 122%. Written queries were not run on this set.

**Did not help.** Each was run with the square root of the rarity of a word, and lost answers with
written queries at 3000 notes. There the present code is 1 point above whole notes.

- A higher floor for passages, to stop early: 5 points below whole notes at 0.7, 8 at 0.8.
- To stop unless a passage is close to the best or brings new words of the query: 5 to 7 below.
- A larger lead for memories: 2 to 5 below. Another share for the rank of the note: 1 to 2 below,
  though some of these find 1 or 2 points more than the present code at 100 notes.

**Token estimate.** Its costs are a linear program over about 6,000 passages: English, Portuguese,
Rust, TypeScript, ids and other scripts. The counts come from o200k, cl100k, Llama 3 and Claude 2, and
half of the passages were kept for checking. It never counted fewer than these four, and typically
counts 1.5 times the highest. That margin is for newer Claude models, whose documentation speaks of
about 30% more tokens. This was not measured. Against Claude 2 plus 30% it is typically 1.1 to 1.2
times, with some passages below, but none of 560 whole answers went over its budget. A new fit was not
clearly better. It can count too few for Llama 2.

**Speed.** 5,000 memories and 50,000 notes on a busy machine, shortly before the last changes to the
code, half of the calls within: recall 21 ms, briefing 12 ms, recall in a new process 266 ms. The first
build of the index takes 9 seconds. Measure again with `cargo bench -p memory`.

**Next steps**

1. Make the benchmark able to use the written queries.
2. Try the square root of the rarity alone, and count how many separate words of the query a passage
   has. Most of the questions that written queries still miss lose to a passage with one very rare word.
3. Mark or leave out the old decision that is still shown as current.
4. Write new held-out questions, because the present ones have been used, and ask more than 48.
