//! What a plugin is for, as something that a user would notice. Each check starts the plugin again
//! on a vault of its own.

use std::{collections::BTreeMap, path::Path, process::Command, thread, time::Duration};

use plugin_host::{
    DomEvent, FormFactor, Host as _, HostEvent, HttpRequest, HttpResponse, VaultPath,
    dom::{Document, NodeId},
};
use serde_json::{Value, json};

use crate::{
    report::Stage,
    session::{Session, Setup, with_class},
};

pub struct Check {
    plugin: &'static str,
    pub expects: &'static str,
    setup: Setup,
    act: fn(&mut Session) -> Result<(), String>,
}

impl Check {
    pub fn run(&self, folder: &Path, form_factor: FormFactor) -> Result<(), String> {
        let mut session =
            Session::start(folder, form_factor, self.setup).map_err(|error| error.to_string())?;
        session.enable().map_err(|error| error.to_string())?;
        (self.act)(&mut session).map_err(|error| {
            session.collect(Stage::Check);
            let observed = &session.observed;
            let clue = (observed.failures.last().map(|failure| &failure.error))
                .or(observed.logged_errors.last())
                .or(observed.notices.last());
            clue.map_or_else(|| error.clone(), |clue| format!("{error} ({clue})"))
        })
    }
}

pub fn of(plugin: &str) -> Option<&'static Check> {
    CHECKS.iter().find(|check| check.plugin == plugin)
}

const CHECKS: &[Check] = &[
    Check {
        plugin: "dataview",
        expects: "a DQL table lists both books by rating, an inline field shows its value, and scripts \
                  run",
        setup: Setup {
            data: Some(r#"{"enableDataviewJs": true, "enableInlineDataviewJs": true}"#),
            files: &[(
                "Books.md",
                "# Books\n\n```dataview\nTABLE rating, author FROM #book SORT rating DESC\n```\n\n\
                 Best is `= [[Dune]].rating`, they say.\n\nMine is [mood:: happy].\n\n\
                 ```dataviewjs\nconst books = dv.pages('#book')\ndv.list(books.file.name)\n\
                 this.container.createEl('b', { text: `${books.length} books` })\n```\n\n\
                 There are `$= dv.pages('#book').length` books.\n",
            )],
            open: Some("Books.md"),
        },
        act: |session| {
            let query = session.render_section("Books.md", "```dataview")?;
            session.wait_for("the table", |session| {
                let text = session.text(query);
                let dune = text.find("Frank Herbert")?;
                let emma = text.find("Jane Austen")?;
                (dune < emma).then_some(())
            })?;
            let inline = session.render_section("Books.md", "Best is")?;
            session.wait_for("the inline query", |session| {
                session.text(inline).contains("Best is 5,").then_some(())
            })?;
            let inline = session.render_section("Books.md", "Mine is")?;
            session.wait_for("the inline field", |session| {
                session.read(|document| {
                    let field = with_class(document, inline, "inline-field-value");
                    let text = document.text_content(*field.first()?);
                    (text == "happy").then_some(())
                })
            })?;
            let script = session.render_section("Books.md", "```dataviewjs")?;
            session.wait_for("the script", |session| {
                let text = session.text(script);
                ["Dune", "Emma", "2 books"]
                    .iter()
                    .all(|part| text.contains(part))
                    .then_some(())
            })?;
            let inline = session.render_section("Books.md", "There are")?;
            session.wait_for("the inline script", |session| {
                let text = session.text(inline);
                text.contains("There are 2 books").then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-tasks-plugin",
        expects: "a query block lists the open task and leaves out the finished one",
        setup: Setup {
            files: &[("Tasks.md", "# Tasks\n\n```tasks\nnot done\n```\n")],
            open: Some("Tasks.md"),
            ..NOTHING
        },
        act: |session| {
            let query = session.render_section("Tasks.md", "```tasks")?;
            session.wait_for("the open task", |session| {
                session
                    .text(query)
                    .contains("Write the report")
                    .then_some(())
            })?;
            refuse(
                session.text(query).contains("Buy milk"),
                "a finished task is listed",
            )
        },
    },
    Check {
        plugin: "obsidian-kanban",
        expects: "a board note opens as a board with its lanes and cards",
        setup: Setup {
            files: &[(
                "Board.md",
                "---\n\nkanban-plugin: board\n\n---\n\n## Doing\n\n- [ ] Paint the door\n\n\n\
                 ## Done\n\n- [x] Buy paint\n",
            )],
            ..NOTHING
        },
        act: |session| {
            session.open_note("Board.md")?;
            let board = session.wait_for("the board", |session| {
                let mut leaves = session.observed.leaves.iter();
                leaves.find(|leaf| leaf.view_type == "kanban").cloned()
            })?;
            session.wait_for("the lanes and cards", |session| {
                let text = session.text(board.node);
                ["Doing", "Paint the door", "Done", "Buy paint"]
                    .iter()
                    .all(|part| text.contains(part))
                    .then_some(())
            })
        },
    },
    Check {
        plugin: "breadcrumbs",
        expects: "a tree block lists the notes that say they are below this one, over two levels",
        setup: Setup {
            files: &[
                (
                    "Forest.md",
                    "# Forest\n\n```breadcrumbs\ntype: tree\nfields: [down]\n```\n",
                ),
                ("Oak.md", "---\nup: \"[[Forest]]\"\n---\n"),
                ("Acorn.md", "---\nup: \"[[Oak]]\"\n---\n"),
            ],
            open: Some("Forest.md"),
            ..NOTHING
        },
        act: |session| {
            session.run_command("breadcrumbs:rebuild-graph")?;
            let tree = session.render_section("Forest.md", "```breadcrumbs")?;
            session.wait_for("the notes below", |session| {
                let text = session.text(tree);
                (text.find("Oak")? < text.find("Acorn")?).then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-zotero-desktop-connector",
        expects: "a citation chosen in Zotero goes into the note, and an import makes a note of the book",
        setup: Setup {
            files: &[
                ("Paper.md", "See "),
                (
                    "Book template.md",
                    "# {{title}}\nBy {{creators[0].lastName}}, {{date | format(\"YYYY\")}}\n",
                ),
            ],
            open: Some("Paper.md"),
            data: Some(
                r#"{"citeFormats":[{"name":"Cite","format":"pandoc"}],
                "exportFormats":[{"name":"Book","outputPathTemplate":"Books/{{citekey}}.md",
                "templatePath":"Book template.md"}]}"#,
            ),
        },
        act: |session| {
            session.host.serve(zotero);
            let plugin = "obsidian-zotero-desktop-connector";
            session.run_command(&format!("{plugin}:zdc-Cite"))?;
            session.wait_for("the citation", |session| {
                session
                    .host
                    .editor_text()?
                    .contains("@dune1965")
                    .then_some(())
            })?;
            session.run_command(&format!("{plugin}:zdc-exp-Book"))?;
            session.wait_for("the imported note", |session| {
                (session.host.file("Books/dune1965.md")?.trim() == "# Dune\nBy Herbert, 1965")
                    .then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-citation-plugin",
        expects: "a book from a library in the vault goes into the note as a citation",
        setup: Setup {
            files: &[
                ("Paper.md", "See "),
                (
                    "library.bib",
                    "@book{dune1965,\n  title = {Dune},\n  author = {Herbert, Frank},\n  \
                     date = {1965},\n}\n",
                ),
            ],
            open: Some("Paper.md"),
            data: Some(r#"{"citationExportPath":"library.bib","citationExportFormat":"biblatex"}"#),
        },
        act: |session| {
            session.run_command("obsidian-citation-plugin:insert-markdown-citation")?;
            let book = session.wait_for("the book in the list", |session| {
                session.read(|document| {
                    with_class(document, NodeId::DOCUMENT, "zoteroResult")
                        .first()
                        .copied()
                })
            })?;
            session.click(book);
            session.wait_for("the citation", |session| {
                (session.host.editor_text()?.contains("[@dune1965]")).then_some(())
            })
        },
    },
    Check {
        plugin: "copilot",
        expects: "a prompt of the user sends the selected text to a model, whose answer goes into the note or \
                  takes the place of the selection",
        setup: Setup {
            files: &[
                ("Line.md", "the quick fox"),
                (
                    "copilot/copilot-custom-prompts/Shout.md",
                    "Shout this: {copilot-selection}",
                ),
            ],
            open: Some("Line.md"),
            data: Some(
                r#"{"settingsVersion":17,"quickCommandModelKey":"parrot","providers":{"local":{"providerId":"local","providerType":"openai-compatible",
                "displayName":"Local","baseUrl":"http://localhost:1234/v1","requiresApiKey":false,
                "origin":{"kind":"byok"},"addedAt":1}},
                "configuredModels":[{"configuredModelId":"parrot","providerId":"local",
                "info":{"id":"parrot","displayName":"Parrot"},"configuredAt":1}],
                "backends":{"chat":{"enabledModels":["parrot"]}}}"#,
            ),
        },
        act: |session| {
            session.host.serve(language_model);
            session.host.select(0, 13);
            session.run_command("copilot:shout")?;
            let insert = session.wait_for("the answer", |session| {
                session.read(|document| button(document, "Insert"))
            })?;
            session.click(insert);
            session.wait_for("the answer in the note", |session| {
                let text = session.host.editor_text()?;
                (text.contains("the quick fox") && text.contains("THE QUICK FOX")).then_some(())
            })?;
            session.host.select(0, 13);
            session.run_command("copilot:shout")?;
            let replace = session.wait_for("the second answer", |session| {
                session.read(|document| button(document, "Replace"))
            })?;
            session.click(replace);
            session.wait_for("the answer in place of the selection", |session| {
                let text = session.host.editor_text()?;
                (!text.contains("the quick fox")).then_some(())
            })
        },
    },
    Check {
        plugin: "templater-obsidian",
        expects: "a template runs its code and a script of the user, includes a note, and makes one",
        setup: Setup {
            files: &[
                (
                    "Letter.md",
                    "---\nrating: 4\n---\n\
                     Title: <% tp.file.title %>, sum: <% 6 * 7 %>, rating: <% tp.frontmatter.rating %>\n\
                     <%* for (const day of [0, 7]) { -%>\n\
                     - <% tp.date.now(\"dddd D MMMM YYYY\", day, \"2024-02-26\", \"YYYY-MM-DD\") %>\n\
                     <%* } -%>\n\
                     <% await tp.file.include(\"[[Part]]\") %>\n\
                     <% tp.user.greet(\"José\") %>\n\
                     <%* await tp.file.create_new(\"made by \" + tp.file.title, \"Made\") -%>\n",
                ),
                ("Part.md", "included at <% tp.file.folder(true) %>"),
                (
                    "Scripts/greet.js",
                    "module.exports = (name) => `Olá, ${name} 🍍`",
                ),
                (
                    "Templates/Book.md",
                    "---\nstatus: reading\nauthor:\ntags: [book, new]\n---\n\
                     Pages: <% tp.file.cursor() %> read\n",
                ),
                (
                    "Dune.md",
                    "---\n# Mine\nauthor: Herbert\nstatus: wanted\ntags:\n  - book\n---\nNotes. ",
                ),
            ],
            open: Some("Letter.md"),
            data: Some(
                r#"{"user_scripts_folder":"Scripts","templates_folder":"Templates","auto_jump_to_cursor":true,
                "enabled_templates_hotkeys":["Templates/Book.md"]}"#,
            ),
        },
        act: |session| {
            session.run_command("templater-obsidian:replace-in-file-templater")?;
            session.wait_for("the expanded template", |session| {
                let expected = "---\nrating: 4\n---\n\
                    Title: Letter, sum: 42, rating: 4\n\
                    - Monday 26 February 2024\n- Monday 4 March 2024\n\
                    included at /\nOlá, José 🍍\n";
                (session.host.file("Letter.md")? == expected).then_some(())
            })?;
            session.wait_for("the note that the template makes", |session| {
                (session.host.file("Made.md")? == "made by Letter").then_some(())
            })?;
            session.open_note("Dune.md")?;
            let end = session.host.editor_text().unwrap_or_default().len();
            session.host.select(end, end);
            session.run_command("templater-obsidian:Templates/Book.md")?;
            session.wait_for("the inserted template and its caret", |session| {
                let before = "---\n# Mine\nauthor: Herbert\nstatus: reading\ntags:\n  - book\n  \
                              - new\n---\nNotes. Pages: ";
                let editor = session.host.editor().ok()??;
                let caret = editor.selections.first()?.head;
                (editor.text == format!("{before} read\n") && caret == before.len()).then_some(())
            })
        },
    },
    Check {
        plugin: "calendar",
        expects: "the calendar shows the days of a month, and the next month after a click",
        setup: NOTHING,
        act: |session| {
            let leaf = session.wait_for("the calendar pane", |session| {
                session.observed.leaves.first().cloned()
            })?;
            let days = session.wait_for("the days", |session| {
                let text = session.text(leaf.node);
                (1..=28)
                    .all(|day| text.contains(&day.to_string()))
                    .then_some(text)
            })?;
            let arrows = session.read(|document| with_class(document, leaf.node, "arrow"));
            session.click(*arrows.last().ok_or("there is no arrow")?);
            session.wait_for("the next month", |session| {
                (session.text(leaf.node) != days).then_some(())
            })
        },
    },
    Check {
        plugin: "quickadd",
        expects: "a capture choice adds its text to its note",
        setup: Setup {
            data: Some(
                r#"{"choices":[{"id":"c1","name":"Log","type":"Capture","command":true,
                "appendLink":false,"captureTo":"Log.md","captureToActiveFile":false,
                "createFileIfItDoesntExist":{"enabled":true,"createWithTemplate":false,"template":""},
                "format":{"enabled":true,"format":"captured {{DATE:[works]}}\n"},
                "insertAfter":{"enabled":false,"after":"","insertAtEnd":false,"considerSubsections":false,
                "createIfNotFound":false,"createIfNotFoundLocation":"top"},
                "openFileInNewTab":{"enabled":false,"direction":"vertical","focus":true},
                "openFile":false,"openFileInMode":"default","prepend":true,"task":false}],
                "announceUpdates":false,"version":"99.0.0"}"#,
            ),
            files: &[("Log.md", "Log\n")],
            ..NOTHING
        },
        act: |session| {
            session.run_command("quickadd:choice:c1")?;
            session.wait_for("the captured text", |session| {
                session
                    .host
                    .file("Log.md")?
                    .contains("captured works")
                    .then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-linter",
        expects: "linting the vault removes trailing spaces and leaves a rule that is off alone",
        setup: Setup {
            data: Some(
                r#"{"ruleConfigs":{"trailing-spaces":{"enabled":true,"two-space-line-break":false},
                "heading-blank-lines":{"enabled":false}},"lintOnSave":false,"displayChanged":false,
                "suppressLintAllFilesConfirmationModal":true}"#,
            ),
            files: &[("Draft.md", "# Draft\nOne line.   \nAnother.\t\n")],
            open: Some("Draft.md"),
        },
        act: |session| {
            session.run_command("obsidian-linter:lint-all-files")?;
            session.wait_for("the linted note", |session| {
                (session.host.file("Draft.md")? == "# Draft\nOne line.\nAnother.\n").then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-style-settings",
        expects: "a style sheet's settings appear, and turning one on adds its class to the page",
        setup: NOTHING,
        act: |session| {
            let settings = session.open_settings()?;
            session.wait_for("the heading of the style sheet", |session| {
                session
                    .text(settings)
                    .contains("Sample style")
                    .then_some(())
            })?;
            if let Some(heading) = session.read(|document| {
                with_class(document, settings, "is-collapsed")
                    .first()
                    .copied()
            }) {
                session.click(heading);
            }
            let toggle = session.wait_for("the switch of the setting", |session| {
                session.read(|document| {
                    let toggles = with_class(document, settings, "checkbox-container");
                    toggles.first().copied()
                })
            })?;
            session.click(toggle);
            session.wait_for("the class on the page", |session| {
                session.read(|document| document.find_class("sample-wide").map(drop))
            })
        },
    },
    Check {
        plugin: "table-editor-obsidian",
        expects: "formatting pads every cell of the table to the width of its column",
        setup: Setup {
            files: &[("Table.md", "|Name|N|\n|-|-|\n|Dune|5|\n")],
            open: Some("Table.md"),
            ..NOTHING
        },
        act: |session| {
            session.host.select(2, 2);
            session.run_command("table-editor-obsidian:format-table")?;
            session.wait_for_note(
                "Table.md",
                "| Name | N   |\n| ---- | --- |\n| Dune | 5   |\n",
            )
        },
    },
    Check {
        plugin: "obsidian-text-format",
        expects: "the selected word becomes upper case",
        setup: ONE_LINE,
        act: |session| {
            session.host.select(4, 9);
            session.run_command("obsidian-text-format:uppercase")?;
            session.wait_for_note("Line.md", "The QUICK fox.\n")
        },
    },
    Check {
        plugin: "url-into-selection",
        expects: "a copied address turns the selected word into a link",
        setup: ONE_LINE,
        act: |session| {
            session.host.copy("https://example.com/");
            session.host.select(4, 9);
            session.run_command("url-into-selection:paste-url-into-selection")?;
            session.wait_for_note("Line.md", "The [quick](https://example.com/) fox.\n")
        },
    },
    Check {
        plugin: "highlightr-plugin",
        expects: "the selected word is marked with the chosen color",
        setup: ONE_LINE,
        act: |session| {
            session.host.select(4, 9);
            session.run_command("highlightr-plugin:Pink")?;
            session.wait_for("the mark", |session| {
                let text = session.host.file("Line.md")?;
                (text.starts_with("The <mark") && text.contains(">quick</mark> fox.")).then_some(())
            })
        },
    },
    Check {
        plugin: "nldates-obsidian",
        expects: "the date command writes today's date",
        setup: ONE_LINE,
        act: |session| {
            session.run_command("nldates-obsidian:nlp-today")?;
            session.wait_for("the date", |session| {
                let text = session.host.file("Line.md")?;
                let date = text.strip_suffix("The quick fox.\n")?;
                let digits = date.chars().filter(char::is_ascii_digit).count();
                (date.contains("-") && digits == 8).then_some(())
            })
        },
    },
    Check {
        plugin: "note-refactor-obsidian",
        expects: "a note split by headings becomes one note per heading",
        setup: Setup {
            files: &[("Long.md", "# First\n\nAlpha.\n\n# Second\n\nBeta.\n")],
            open: Some("Long.md"),
            ..NOTHING
        },
        act: |session| {
            session.run_command("note-refactor-obsidian:app:split-note-by-heading-h1")?;
            session.wait_for("both notes", |session| {
                let has = |path, text| session.host.file(path).is_some_and(|it| it.contains(text));
                (has("First.md", "Alpha.") && has("Second.md", "Beta.")).then_some(())
            })
        },
    },
    Check {
        plugin: "find-unlinked-files",
        expects: "the report names the note that nothing links to",
        setup: NOTHING,
        act: |session| {
            session.run_command("find-unlinked-files:find-unlinked-files")?;
            session.wait_for("the report", |session| {
                let report = session.host.file("orphaned files output.md")?;
                (report.contains("[[Dune.md]]") && !report.contains("Plan")).then_some(())
            })
        },
    },
    Check {
        plugin: "better-word-count",
        expects: "the status bar counts the words of the open note",
        setup: ONE_LINE,
        act: |session| {
            session.wait_for("the count", |session| {
                session.read(|document| {
                    with_class(document, NodeId::DOCUMENT, "status-bar-item")
                        .iter()
                        .any(|item| document.text_content(*item).contains("3 words"))
                        .then_some(())
                })
            })
        },
    },
    Check {
        plugin: "recent-files-obsidian",
        expects: "the pane lists a note that was opened, and opens it again after a click",
        setup: NOTHING,
        act: |session| {
            session.run_command("recent-files-obsidian:recent-files-open")?;
            session.open_note("Books/Dune.md")?;
            session.open_note("Books/Emma.md")?;
            let leaf = session.wait_for("the pane", |session| {
                let mut leaves = session.observed.leaves.iter();
                leaves
                    .find(|leaf| leaf.view_type == "recent-files")
                    .cloned()
            })?;
            let item = session.wait_for("the opened note", |session| {
                session.read(|document| {
                    with_class(document, leaf.node, "tree-item-self")
                        .into_iter()
                        .find(|item| document.text_content(*item) == "Dune")
                })
            })?;
            session.click(item);
            session.wait_for("the note in the editor", |session| {
                session.host.editor_text()?.contains("# Dune").then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-checklist-plugin",
        expects: "the pane lists the open item of a tagged list, and a click completes it",
        setup: Setup {
            files: &[("List.md", "#todo\n\n- [ ] Water the plants\n")],
            ..NOTHING
        },
        act: |session| {
            let leaf = session.open_view("todo")?;
            session.wait_for("the open item", |session| {
                session
                    .text(leaf.node)
                    .contains("Water the plants")
                    .then_some(())
            })?;
            let toggle = session.read(|document| {
                with_class(document, leaf.node, "checklist-task-toggle")
                    .first()
                    .copied()
            });
            session.click(toggle.ok_or("there is no toggle")?);
            session.wait_for_note("List.md", "#todo\n\n- [x] Water the plants\n")
        },
    },
    Check {
        plugin: "obsidian-reminder-plugin",
        expects: "the pane lists the reminder of a task",
        setup: Setup {
            files: &[("Calls.md", "- [ ] Call the bank (@2024-03-01 09:00)\n")],
            ..NOTHING
        },
        act: |session| {
            let leaf = session.open_view("reminder-list")?;
            session.wait_for("the reminder", |session| {
                session
                    .text(leaf.node)
                    .contains("Call the bank")
                    .then_some(())
            })
        },
    },
    Check {
        plugin: "buttons",
        expects: "a button block becomes a button with its name",
        setup: Setup {
            files: &[(
                "Buttons.md",
                "# Buttons\n\n```button\nname Press me\ntype link\naction https://example.com/\n```\n",
            )],
            open: Some("Buttons.md"),
            ..NOTHING
        },
        act: |session| {
            let section = session.render_section("Buttons.md", "```button")?;
            let button = session.wait_for("the button", |session| {
                session.read(|document| {
                    let mut nodes = document.descendants(section).map(|(id, _)| id);
                    nodes.find(|id| {
                        document.element(*id).is_some_and(|it| &*it.tag == "button")
                            && document.text_content(*id) == "Press me"
                    })
                })
            })?;
            session.click(button);
            session.wait_for("the opened address", |session| {
                let mut urls = session.host.opened_urls().into_iter();
                urls.any(|url| url == "https://example.com/").then_some(())
            })
        },
    },
    Check {
        plugin: "homepage",
        expects: "the note chosen as the home page opens with the vault, and again by its command",
        setup: Setup {
            data: Some(
                r#"{"version":5,"homepages":{"Main Homepage":{"value":"Projects/Plan.md","kind":"File","manualOpenMode":"Replace last note","view":"Default view"}},"separateMobile":false}"#,
            ),
            open: Some("Welcome.md"),
            ..NOTHING
        },
        act: |session| {
            let is_home = |session: &Session| {
                let text = session.host.editor_text()?;
                text.contains("Back to [[Welcome]]").then_some(())
            };
            session.wait_for("the home page", is_home)?;
            session.open_note("Welcome.md")?;
            session.run_command("homepage:open-homepage")?;
            session.wait_for("the home page after the command", is_home)
        },
    },
    Check {
        plugin: "obsidian-outliner",
        expects: "its commands indent a list item and move it below the next one with what it holds",
        setup: Setup {
            files: &[("List.md", "- One\n- Two\n\t- Deep\n- Three\n")],
            open: Some("List.md"),
            ..NOTHING
        },
        act: |session| {
            session.host.select(10, 10);
            session.run_command("obsidian-outliner:move-list-item-down")?;
            session.wait_for_note("List.md", "- One\n- Three\n- Two\n\t- Deep\n")?;
            session.run_command("obsidian-outliner:indent-list")?;
            session.wait_for_note("List.md", "- One\n- Three\n\t- Two\n\t\t- Deep\n")
        },
    },
    Check {
        plugin: "obsidian-admonition",
        expects: "an ad-note block becomes a titled box with formatted text",
        setup: Setup {
            files: &[(
                "Box.md",
                "# Box\n\n```ad-note\ntitle: Remember\nThe **door** is open.\n```\n",
            )],
            open: Some("Box.md"),
            ..NOTHING
        },
        act: |session| {
            let section = session.render_section("Box.md", "```ad-note")?;
            session.wait_for("the box", |session| {
                session.read(|document| {
                    let title = *with_class(document, section, "callout-title").first()?;
                    let content = *with_class(document, section, "callout-content").first()?;
                    let mut nodes = document.descendants(content).map(|(id, _)| id);
                    let bold = nodes.find(|id| {
                        (document.element(*id)).is_some_and(|it| &*it.tag == "strong")
                    })?;
                    (document.text_content(title).contains("Remember")
                        && document.text_content(bold) == "door")
                        .then_some(())
                })
            })
        },
    },
    Check {
        plugin: "obsidian-advanced-uri",
        expects: "its command copies the address of the open note",
        setup: Setup {
            open: Some("Projects/Plan.md"),
            ..NOTHING
        },
        act: |session| {
            session.run_command("obsidian-advanced-uri:copy-uri-current-file-simple")?;
            session.wait_for("the address", |session| {
                let copied = session.host.copied();
                copied.contains("Projects%2FPlan").then_some(())
            })
        },
    },
    Check {
        plugin: "omnisearch",
        expects: "its window finds a note by a word of its text",
        setup: NOTHING,
        act: |session| {
            session.run_command("omnisearch:show-modal")?;
            let input = session.search_field()?;
            session.type_into(input, "Austen");
            session.wait_for("the result", |session| {
                session.read(|document| {
                    let found = with_class(document, NodeId::DOCUMENT, "omnisearch-result");
                    document
                        .text_content(*found.first()?)
                        .contains("Emma")
                        .then_some(())
                })
            })
        },
    },
    Check {
        plugin: "obsidian-spaced-repetition",
        expects: "reviewing a card shows its question, then its answer, and writes when it is due",
        setup: Setup {
            files: &[("Cards.md", "#flashcards\n\nCapital of Peru::Lima\n")],
            open: Some("Cards.md"),
            ..NOTHING
        },
        act: |session| {
            session.run_command("obsidian-spaced-repetition:srs-review-flashcards-in-note")?;
            let show = session.wait_for("the question", |session| {
                session.read(|document| {
                    document
                        .text_content(NodeId::DOCUMENT)
                        .contains("Capital of Peru")
                        .then(|| button(document, "Show Answer"))?
                })
            })?;
            session.click(show);
            let easy = session.wait_for("the answer", |session| {
                session.read(|document| {
                    let easy = with_class(document, NodeId::DOCUMENT, "sr-easy-button");
                    let mut content =
                        with_class(document, NodeId::DOCUMENT, "sr-content").into_iter();
                    (content.any(|node| document.text_content(node).contains("Lima")))
                        .then(|| easy.first().copied())?
                })
            })?;
            session.click(easy);
            session.wait_for("the date in the note", |session| {
                session
                    .host
                    .file("Cards.md")?
                    .contains("<!--SR:!")
                    .then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-day-planner",
        expects: "the timeline shows a task of today at its time",
        setup: NOTHING,
        act: |session| {
            let today = Command::new("date").arg("+%Y-%m-%d.md").output();
            let today = today.map_err(|error| error.to_string())?.stdout;
            let note = VaultPath::parse(String::from_utf8_lossy(&today).trim())
                .map_err(|error| error.to_string())?;
            let plan = "# Day planner\n\n- [ ] 10:00 - 11:00 Call Ana\n";
            (session.host.save(&note, plan)).map_err(|error| error.to_string())?;
            let leaf = session.open_view("planner-timeline")?;
            session.wait_for("the task", |session| {
                session.text(leaf.node).contains("Call Ana").then_some(())
            })
        },
    },
    Check {
        plugin: "editing-toolbar",
        expects: "its command makes the selection bold",
        setup: ONE_LINE,
        act: |session| {
            session.host.select(4, 9);
            session.run_command("editing-toolbar:toggle-bold")?;
            session.wait_for_note("Line.md", "The **quick** fox.\n")
        },
    },
    Check {
        plugin: "notebook-navigator",
        expects: "its view lists the folders of the vault",
        setup: NOTHING,
        act: |session| {
            let leaf = session.open_view("notebook-navigator")?;
            session.wait_for("the folders", |session| {
                let text = session.text(leaf.node);
                ["Books", "Projects"]
                    .iter()
                    .all(|part| text.contains(part))
                    .then_some(())
            })
        },
    },
    Check {
        plugin: "tasknotes",
        expects: "a task written in its window becomes a note",
        setup: Setup {
            data: Some(r#"{"storeTitleInFilename":true}"#),
            ..NOTHING
        },
        act: |session| {
            session.run_command("tasknotes:create-new-task")?;
            let title = session.wait_for("the title", |session| {
                session.read(|document| {
                    let fields = with_class(document, NodeId::DOCUMENT, "title-input-detailed");
                    fields.first().copied()
                })
            })?;
            session.type_into(title, "Water the plants");
            let create = session.wait_for("the button", |session| {
                session.read(|document| button(document, "Create task"))
            })?;
            session.click(create);
            session.wait_for("the note", |session| {
                let note = session.host.file("TaskNotes/Tasks/Water the plants.md")?;
                note.contains("status: open").then_some(())
            })
        },
    },
    Check {
        plugin: "various-complements",
        expects: "it completes a word that the note already has",
        setup: Setup {
            files: &[("Animals.md", "The hippopotamus sleeps.\n\nA hippo\n")],
            ..NOTHING
        },
        act: |session| {
            let note = VaultPath::parse("Animals.md").map_err(|error| error.to_string())?;
            session.open_note("Animals.md")?;
            let mut typed = ["hippo", "hipp"].into_iter().cycle();
            let (index, offer) = session.wait_for("the word", |session| {
                let text = format!("The hippopotamus sleeps.\n\nA {}", typed.next()?);
                session.host.save(&note, &text).ok()?;
                session.host.select(text.len(), text.len());
                thread::sleep(Duration::from_millis(200));
                let offer = session.plugin.suggest(&note).wait_blocking().ok()??;
                let mut items = offer.items.iter();
                let index = items.position(|item| item.label == "hippopotamus")?;
                Some((index, offer))
            })?;
            let choice = (session.plugin).choose_suggestion(index, offer.from, offer.to);
            choice.wait_blocking().map_err(|error| error.to_string())?;
            session.wait_for("the word in the note", |session| {
                let text = session.host.file("Animals.md")?;
                text.contains("\n\nA hippopotamus").then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-meta-bind-plugin",
        expects: "a toggle in the text changes the property that it is bound to",
        setup: Setup {
            files: &[(
                "Bind.md",
                "---\ndone: false\n---\n\nDone `INPUT[toggle:done]`\n",
            )],
            open: Some("Bind.md"),
            ..NOTHING
        },
        act: |session| {
            let section = session.render_section("Bind.md", "Done")?;
            let toggle = session.wait_for("the toggle", |session| {
                session.read(|document| {
                    with_class(document, section, "checkbox-container")
                        .first()
                        .copied()
                })
            })?;
            session.click(toggle);
            session.wait_for("the property", |session| {
                session
                    .host
                    .file("Bind.md")?
                    .contains("done: true")
                    .then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-auto-link-title",
        expects: "a selected address becomes a link with the title of its page",
        setup: Setup {
            files: &[("Link.md", "https://example.com/dune\n")],
            open: Some("Link.md"),
            ..NOTHING
        },
        act: |session| {
            session.host.serve(dune_page);
            session.host.select(0, 24);
            session.run_command("obsidian-auto-link-title:enhance-url-with-title")?;
            session.wait_for_note("Link.md", "[Dune, a novel](https://example.com/dune)\n")
        },
    },
    Check {
        plugin: "folder-notes",
        expects: "its command makes a note for the folder of the open one",
        setup: Setup {
            open: Some("Projects/Plan.md"),
            ..NOTHING
        },
        act: |session| {
            session.run_command("folder-notes:create-folder-note-for-current-folder")?;
            session.wait_for("the note of the folder", |session| {
                session.host.file("Projects/Projects.md").map(drop)
            })
        },
    },
    Check {
        plugin: "obsidian-quiet-outline",
        expects: "its view lists the headings of the open note",
        setup: Setup {
            data: Some(r#"{"expand_level":"2"}"#),
            open: Some("Projects/Plan.md"),
            ..NOTHING
        },
        act: |session| {
            session.run_command("obsidian-quiet-outline:quiet-outline")?;
            let leaf = session.wait_for("the view", |session| {
                session.observed.leaves.last().cloned()
            })?;
            session.wait_for("the headings", |session| {
                let text = session.text(leaf.node);
                (text.contains("Plan") && text.contains("Steps")).then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-tracker",
        expects: "a summary adds up a property of the daily notes, and a chart draws it",
        setup: Setup {
            files: &[
                ("Days/2024-01-01.md", "---\nwalked: 3\n---\n"),
                ("Days/2024-01-02.md", "---\nwalked: 4\n---\n"),
                (
                    "Walks.md",
                    "# Walks\n\n```tracker\nsearchType: frontmatter\nsearchTarget: walked\nfolder: Days\n\
                     startDate: 2024-01-01\nendDate: 2024-01-31\nsummary:\n    template: \"{{sum()}} km\"\n```\n\n\
                     ```tracker\nline:\n    title: Walked\nsearchType: frontmatter\nsearchTarget: walked\n\
                     folder: Days\nstartDate: 2024-01-01\nendDate: 2024-01-05\n```\n",
                ),
            ],
            open: Some("Walks.md"),
            ..NOTHING
        },
        act: |session| {
            let summary = session.render_section("Walks.md", "```tracker")?;
            session.wait_for("the sum", |session| {
                session.text(summary).contains("7.0 km").then_some(())
            })?;
            let chart = session.render_section("Walks.md", "```tracker\nline:")?;
            session.wait_for("the line", |session| {
                let has_line =
                    |document: &_| !with_class(document, chart, "tracker-line").is_empty();
                session.read(has_line).then_some(())
            })
        },
    },
    Check {
        plugin: "file-tree-alternative",
        expects: "a click on a folder of its tree lists the notes in it",
        setup: NOTHING,
        act: |session| {
            let leaf = session.open_view("file-tree-view")?;
            let folder = session.wait_for("the folder", |session| {
                session.read(|document| {
                    let names = with_class(document, leaf.node, "oz-folder-name").into_iter();
                    names
                        .into_iter()
                        .find(|name| document.text_content(*name).starts_with("Books"))
                })
            })?;
            session.click(folder);
            session.wait_for("the notes", |session| {
                let text = session.text(leaf.node);
                (text.contains("Dune") && text.contains("Emma")).then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-tagfolder",
        expects: "its view shows the tags of the vault as folders",
        setup: NOTHING,
        act: |session| {
            let leaf = session.open_view("tagfolder-view")?;
            session.wait_for("the tags", |session| {
                session.text(leaf.node).contains("book").then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-another-quick-switcher",
        expects: "its window finds a note by its name, and Enter opens it",
        setup: NOTHING,
        act: |session| {
            session
                .run_command("obsidian-another-quick-switcher:search-command_file-name-search")?;
            let input = session.search_field()?;
            session.type_into(input, "emm");
            session.wait_for("the result", |session| {
                session.read(|document| {
                    let found =
                        with_class(document, NodeId::DOCUMENT, "another-quick-switcher__item");
                    document
                        .text_content(*found.first()?)
                        .contains("Emma")
                        .then_some(())
                })
            })?;
            session.press(input, "Enter");
            session.wait_for("the open note", |session| {
                let text = session.host.editor_text()?;
                text.contains("Jane Austen").then_some(())
            })
        },
    },
    Check {
        plugin: "obsidian-5e-statblocks",
        expects: "a block becomes the sheet of a creature",
        setup: Setup {
            files: &[(
                "Goblin.md",
                "# Goblin\n\n```statblock\nname: Goblin\nac: 15\nhp: 7\nstats: [8, 14, 10, 10, 8, 8]\n```\n",
            )],
            open: Some("Goblin.md"),
            ..NOTHING
        },
        act: |session| {
            let block = session.render_section("Goblin.md", "```statblock")?;
            session.wait_for("the sheet", |session| {
                let text = session.text(block);
                ["Goblin", "Armor Class", "Dex 14 +2"]
                    .iter()
                    .all(|part| text.contains(part))
                    .then_some(())
            })
        },
    },
    Check {
        plugin: "periodic-notes",
        expects: "its command makes the note of this week from the template of the user",
        setup: Setup {
            data: Some(
                r#"{"weekly":{"enabled":true,"format":"[This week]","folder":"Daily","template":"Templates/Note.md"}}"#,
            ),
            ..NOTHING
        },
        act: |session| {
            session.run_command("periodic-notes:open-weekly-note")?;
            session.wait_for_note("Daily/This week.md", "# This week\n")
        },
    },
];

const ONE_LINE: Setup = Setup {
    files: &[("Line.md", "The quick fox.\n")],
    open: Some("Line.md"),
    ..NOTHING
};

const NOTHING: Setup = Setup {
    data: None,
    files: &[],
    open: None,
};

fn refuse(wrong: bool, problem: &str) -> Result<(), String> {
    if wrong {
        Err(problem.to_owned())
    } else {
        Ok(())
    }
}

impl Session {
    /// Shows the section of a note that starts with `text`, as reading view does.
    fn render_section(&mut self, note: &str, text: &str) -> Result<NodeId, String> {
        let path = VaultPath::parse(note).map_err(|error| error.to_string())?;
        let content = self.host.file(note).ok_or("there is no such note")?;
        let lines: Vec<_> = content.lines().collect();
        let index = (self.host.sections(&path).iter())
            .position(|section| lines[section.line_start..].join("\n").starts_with(text))
            .ok_or("there is no such section")?;
        let section = self.host.show(&path).swap_remove(index);
        let rendered = self.plugin.render_section(&section).wait_blocking();
        rendered
            .map(|section| section.node)
            .map_err(|error| format!("the section failed: {error}"))
    }

    fn search_field(&mut self) -> Result<NodeId, String> {
        self.wait_for("the search field", |session| {
            session.read(|document| {
                let mut nodes = document.descendants(NodeId::DOCUMENT).map(|(id, _)| id);
                nodes.find(|id| (document.element(*id)).is_some_and(|it| &*it.tag == "input"))
            })
        })
    }

    fn type_into(&self, field: NodeId, text: &str) {
        let mut event = DomEvent::new("input", field);
        event.value = Some(text.to_owned());
        self.plugin.send(HostEvent::Dom(event));
    }

    fn press(&self, field: NodeId, key: &str) {
        let mut event = DomEvent::new("keydown", field);
        event.details.insert("key".to_owned(), key.into());
        self.plugin.send(HostEvent::Dom(event));
    }

    fn wait_for_note(&mut self, path: &str, text: &str) -> Result<(), String> {
        self.wait_for("the new text", |session| {
            (session.host.file(path)? == text).then_some(())
        })
        .map_err(|error| match self.host.file(path) {
            Some(text) => format!("{error}, the note holds {text:?}"),
            None => format!("{error}, there is no {path}"),
        })
    }

    fn open_note(&self, path: &str) -> Result<(), String> {
        VaultPath::parse(path)
            .map_err(|error| error.to_string())
            .and_then(|path| self.host.open(&path).map_err(|error| error.to_string()))
    }
}

fn dune_page(request: &HttpRequest) -> Option<HttpResponse> {
    let page = "<!doctype html><html><head><title>Dune, a novel</title></head></html>";
    (request.url == "https://example.com/dune").then(|| HttpResponse {
        status: 200,
        headers: BTreeMap::from([("content-type".to_owned(), "text/html".to_owned())]),
        body: page.into(),
    })
}

/// Zotero with the Better BibTeX extension, where the user always chooses the same book.
fn zotero(request: &HttpRequest) -> Option<HttpResponse> {
    let path = request
        .url
        .strip_prefix("http://127.0.0.1:23119/better-bibtex/")?;
    let book = json!({
        "citationKey": "dune1965", "itemKey": "AB12", "libraryID": 1, "title": "Dune",
        "creators": [{ "firstName": "Frank", "lastName": "Herbert" }], "attachments": [],
        "uri": "http://zotero.org/users/1/items/AB12",
    });
    let body = match path.strip_prefix("cayw?") {
        Some("probe=true") => "ready".to_owned(),
        Some(query) if query.starts_with("format=translate") => {
            json!({ "items": [book] }).to_string()
        }
        Some(_) => "@dune1965".to_owned(),
        None => {
            let call: Value = serde_json::from_slice(request.body.as_ref()?).ok()?;
            let result = match call["method"].as_str()? {
                "item.export" if call["params"][1] == "36a3b0b5-bad0-4a04-b79b-441c7cef77db" => {
                    json!(json!({ "items": [book] }).to_string())
                }
                "item.export" => {
                    json!(json!([{ "issued": { "date-parts": [[1965, 8, 1]] } }]).to_string())
                }
                "item.bibliography" => json!("Herbert, F. (1965). Dune."),
                _ => json!({}),
            };
            json!({ "jsonrpc": "2.0", "result": result }).to_string()
        }
    };
    Some(HttpResponse {
        status: 200,
        headers: BTreeMap::new(),
        body: body.into_bytes(),
    })
}

fn button(document: &Document, label: &str) -> Option<NodeId> {
    document
        .descendants(NodeId::DOCUMENT)
        .find(|(id, _)| {
            (document.element(*id)).is_some_and(|element| &*element.tag == "button")
                && document.text_content(*id).trim().starts_with(label)
        })
        .map(|(id, _)| id)
}

/// A language model behind the usual API, which shouts back what it was asked to shout.
fn language_model(request: &HttpRequest) -> Option<HttpResponse> {
    if request.url != "http://localhost:1234/v1/chat/completions" {
        return None;
    }
    let chunk = json!({
        "id": "1", "object": "chat.completion.chunk", "created": 1, "model": "parrot",
        "choices": [{ "index": 0, "finish_reason": "stop",
            "delta": { "role": "assistant", "content": "THE QUICK FOX" } }],
    });
    Some(HttpResponse {
        status: 200,
        headers: BTreeMap::from([("content-type".to_owned(), "text/event-stream".to_owned())]),
        body: format!("data: {chunk}\n\ndata: [DONE]\n\n").into_bytes(),
    })
}
