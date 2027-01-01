use plugin_host::{HostError, MemoryHost, PluginId, VaultPath};

use crate::{Error, notes::Notes};

const WELCOME: &str = "\
---
tags: [start, demo]
aliases: [Home]
rating: 4
---
# Welcome

See [[Projects/Plan|the plan]], [[Missing note]] and #demo. The score is `= this.rating` of 5.

- [ ] Write the report 📅 2024-02-01
- [x] Buy milk ✅ 2024-01-02

| A | B |
| - | - |
| 1 | 2 |

> [!note] A callout
> With content.

![[Assets/pixel.svg]]
";

const FILES: &[(&str, &str)] = &[
    ("Welcome.md", WELCOME),
    (
        "Projects/Plan.md",
        "---\nstatus: active\n---\n# Plan\n\nBack to [[Welcome]].\n\n## Steps\n\n1. First ^first\n2. \
         Second\n\n```js\nconsole.log(1)\n```\n\nEffort:: 3\n",
    ),
    (
        "Books/Dune.md",
        "---\ntags: book\nrating: 5\nauthor: Frank Herbert\n---\n# Dune\n\nThe opinion:: great\n",
    ),
    (
        "Books/Emma.md",
        "---\ntags: book\nrating: 3\nauthor: Jane Austen\n---\n# Emma\n\nOn [shelf:: 2].\n",
    ),
    ("Daily/2024-01-01.md", "# 2024-01-01\n\nA quiet day.\n"),
    (
        "Board.canvas",
        r#"{"nodes":[{"id":"a","type":"text","text":"Hi","x":0,"y":0,"width":200,"height":60}],"edges":[]}"#,
    ),
    ("Templates/Note.md", "# {{title}}\n"),
    (
        "Assets/pixel.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    ),
];

/// A theme with a setting for style-settings, and a color that plugins can compute.
const THEME: &str = "\
/* @settings
name: Sample style
id: sample-style
settings:
    -
        id: sample-wide
        title: Wide pages
        type: class-toggle
        default: false
*/
body { --text-normal: #222222; --interactive-accent: #705dcf }
.sample-wide { --file-line-width: 100% }
";

pub const FIRST_NOTE: &str = "Welcome.md";

/// A small vault with the kinds of files that plugins look for.
pub fn create(
    plugin: &PluginId,
    manifest: &str,
    data: Option<&str>,
    extra: &[(&str, &str)],
    open: &VaultPath,
) -> Result<MemoryHost, Error> {
    let folder = VaultPath::of_plugin(plugin);
    let own = [("manifest.json", Some(manifest)), ("data.json", data)]
        .into_iter()
        .filter_map(|(name, text)| Some((format!("{folder}/{name}"), text?)));
    let files = FILES
        .iter()
        .chain(extra)
        .map(|&(path, text)| (path.to_owned(), text))
        .chain(own)
        .map(|(path, text)| Ok((VaultPath::parse(&path)?, text.to_owned())))
        .collect::<Result<Vec<_>, Error>>()?;
    let host = MemoryHost::new(files)
        .with_reader(Notes)
        .with_layout_box(1280.0, 800.0);
    host.set_style_sheets([THEME]);
    host.open(open)
        .map_err(|_| HostError::NotFound(open.clone()))?;
    Ok(host)
}
