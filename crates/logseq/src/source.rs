use language::tr;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use import::{
    Findings, Incoming, LeftOut, LeftOutReason, Names, Tree, TreeError, TreeFile, portable,
};
use percent_encoding::percent_decode_str;
use vault::VaultPath;

use crate::{
    Finding,
    block::is_state,
    journal,
    page::{Block, blocks},
};

/// The start of a block, which shows in a reference to it.
const MOST_WORDS: usize = 80;

/// The folder of a graph.
#[derive(Debug)]
pub struct Source {
    tree: PathBuf,
    name: String,
    pub(crate) items: Vec<Item>,
    /// The pages by their names and aliases in lower case, as Logseq finds them.
    pages: HashMap<String, VaultPath>,
    /// The files that are not pages, by their paths in the graph in lower case.
    files: HashMap<String, VaultPath>,
    /// The blocks with an id: their page, and their first words.
    blocks: HashMap<String, (VaultPath, String)>,
    /// The ids that some page has a reference to.
    named: HashSet<String>,
    pub(crate) findings: Findings<Finding>,
    pub(crate) left_out: Vec<LeftOut>,
}

/// A file that comes into the vault.
#[derive(Debug)]
pub(crate) struct Item {
    pub path: VaultPath,
    /// The path in the graph.
    pub key: String,
    pub location: PathBuf,
    pub is_page: bool,
    /// The name of the page in Logseq.
    pub title: String,
}

impl Item {
    /// Whether the name of the note is not that of the page, so that a link to the page needs an alias.
    pub(crate) fn has_other_name(&self) -> bool {
        let (stem, _) = self.path.split_extension();
        let (_, name) = self.title.rsplit_once('/').unwrap_or(("", &self.title));
        self.is_page && stem != name
    }
}

impl Incoming for Item {
    fn path(&self) -> &VaultPath {
        &self.path
    }

    fn key(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.key)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error(transparent)]
    Tree(#[from] TreeError),
    #[error(
        "{}", tr!("choose the folder of a graph, which has “pages” or “journals” in it. For a \
                   graph that Logseq keeps as a database, export it as Markdown first and choose \
                   the folder of the export"))]
    NoPages,
}

impl Source {
    /// Reads the graph at `location`, to import it into the vault at `vault`.
    pub fn read(location: &Path, vault: &Path) -> Result<Self, SourceError> {
        let tree = Tree::read_for(location, vault)?;
        let config = fs::read_to_string(tree.location.join("logseq/config.edn"));
        let format = journal::title_format(&config.unwrap_or_default());
        let mut source = Self {
            tree: tree.location.clone(),
            name: tree.name(),
            items: Vec::new(),
            pages: HashMap::new(),
            files: HashMap::new(),
            blocks: HashMap::new(),
            named: HashSet::new(),
            findings: Findings::default(),
            left_out: tree.left_out,
        };
        let mut names = Names::default();
        let mut aliases = Vec::new();
        for file in tree.files {
            source.add(file, &format, &mut names, &mut aliases);
        }
        if !source.items.iter().any(|item| item.is_page) {
            return Err(SourceError::NoPages);
        }
        // The name of a page wins over the alias of another.
        for (name, path) in aliases {
            source.pages.entry(name).or_insert(path);
        }
        Ok(source)
    }

    fn add(
        &mut self,
        file: TreeFile,
        format: &str,
        names: &mut Names,
        aliases: &mut Vec<(String, VaultPath)>,
    ) {
        let TreeFile { path, location } = file;
        let key = path.as_str().to_owned();
        let (folder, rest) = key.split_once('/').unwrap_or(("", &key));
        let (stem, ending) = path.split_extension();
        let ending = ending.unwrap_or_default().to_lowercase();
        let is_page =
            matches!(folder, "pages" | "journals") && matches!(&*ending, "md" | "markdown");
        match folder {
            // What the app keeps for itself.
            "logseq" => return,
            "whiteboards" => return self.findings.add(Finding::Whiteboard, stem),
            // Where the highlights of a PDF are, next to the file.
            "assets" if ending == "edn" => return,
            _ => {}
        }
        if ending == "org" {
            self.findings.add(Finding::Org, key.clone());
        }
        if !is_page {
            let wanted = match folder {
                "pages" => VaultPath::parse(rest).ok(),
                _ => Some(path.clone()),
            };
            let parent = wanted.as_ref().and_then(VaultPath::parent);
            let parent = parent.unwrap_or_else(VaultPath::root);
            let ending = path.name().strip_prefix(stem).unwrap_or_default();
            let Some(place) = names.take(&parent, stem, &[ending]) else {
                return;
            };
            self.files.insert(key.to_lowercase(), place.clone());
            self.items.push(Item {
                path: place,
                key,
                location,
                is_page,
                title: String::new(),
            });
            return;
        }
        let text = match fs::read(&location) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).replace("\r\n", "\n"),
            Err(error) => {
                self.left_out.push(LeftOut {
                    path: key,
                    reason: LeftOutReason::Unreadable(error.to_string()),
                });
                return;
            }
        };
        let blocks = blocks(&text);
        let page = blocks.iter().find(|block| !is_empty(block));
        let page = page.map_or(&[][..], |block| &block.properties);
        let property = |names: &[&str]| {
            let mut own = page.iter();
            let value = own.find(|(name, _)| names.contains(&&*name.to_lowercase()));
            value
                .map(|(_, value)| *value)
                .filter(|value| !value.is_empty())
        };
        let day = (folder == "journals")
            .then(|| journal::day_of(stem))
            .flatten();
        let title = match (day, property(&["title"])) {
            (Some(day), _) => journal::title(day, format),
            (None, Some(title)) => title.to_owned(),
            (None, None) => page_name(stem),
        };
        if stem.starts_with("hls__") {
            self.findings.add(Finding::Highlights, title.clone());
        }
        let place = match day {
            Some(day) => names.take(&folder_at("journals"), &day.to_string(), &[".md"]),
            None => {
                let parts: Vec<_> = title.split('/').map(portable).collect();
                let (name, parents) = parts
                    .split_last()
                    .map_or(("", &[][..]), |(name, rest)| (&**name, rest));
                let mut parent = match folder {
                    "journals" => folder_at("journals"),
                    _ => VaultPath::root(),
                };
                for part in parents {
                    parent = parent.resolve(part).unwrap_or(parent);
                }
                names.take(&parent, name, &[".md"])
            }
        };
        let Some(place) = place else {
            return;
        };
        self.pages
            .entry(title.to_lowercase())
            .or_insert_with(|| place.clone());
        if let Some(day) = day {
            aliases.push((day.to_string(), place.clone()));
        }
        for alias in property(&["alias", "aliases"])
            .unwrap_or_default()
            .split(',')
        {
            let alias = alias
                .trim()
                .trim_start_matches('#')
                .trim_matches(['[', ']']);
            aliases.push((alias.to_lowercase(), place.clone()));
        }
        for block in &blocks {
            let id = block.properties.iter().find(|(name, _)| *name == "id");
            if let Some((_, id)) = id {
                self.blocks
                    .insert((*id).to_owned(), (place.clone(), words(block)));
            }
        }
        for part in text.split("((").skip(1) {
            if let Some((id, _)) = part.split_once("))") {
                self.named.insert(id.trim().to_owned());
            }
        }
        self.items.push(Item {
            path: place,
            key,
            location,
            is_page,
            title,
        });
    }

    pub fn id(&self) -> String {
        self.tree.to_string_lossy().into_owned()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn note_count(&self) -> usize {
        self.items.iter().filter(|item| item.is_page).count()
    }

    pub fn attachment_count(&self) -> usize {
        self.items.len() - self.note_count()
    }

    pub(crate) fn page(&self, name: &str) -> Option<&VaultPath> {
        self.pages.get(&name.trim().to_lowercase())
    }

    pub(crate) fn file(&self, path: &str) -> Option<&VaultPath> {
        self.files.get(&path.to_lowercase())
    }

    pub(crate) fn block(&self, id: &str) -> Option<(&VaultPath, &str)> {
        let (page, words) = self.blocks.get(id)?;
        Some((page, words))
    }

    /// Whether a page has a reference to the block.
    pub(crate) fn is_named(&self, id: &str) -> bool {
        self.named.contains(id)
    }
}

fn folder_at(name: &str) -> VaultPath {
    VaultPath::parse(name).unwrap_or_else(|_| VaultPath::root())
}

fn is_empty(block: &Block<'_>) -> bool {
    block.properties.is_empty() && block.lines.iter().all(|line| line.trim().is_empty())
}

/// The name of a page from that of its file. A page inside of another has `___` in place of `/`, and `%2F`
/// in older graphs.
fn page_name(stem: &str) -> String {
    let name = stem.replace("___", "/");
    percent_decode_str(&name).decode_utf8_lossy().into_owned()
}

/// What a reference to a block shows: its first line, without what is not text.
fn words(block: &Block<'_>) -> String {
    const MARKS: [char; 12] = ['[', ']', '(', ')', '{', '}', '*', '`', '#', '|', '^', '~'];
    let line = block.lines.iter().find(|line| !line.trim().is_empty());
    let line = line.copied().unwrap_or_default().replace(MARKS, " ");
    let mut words = line.split_whitespace().peekable();
    let is_state = words.peek().is_some_and(|word| is_state(word));
    if is_state {
        words.next();
    }
    let text = words.collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(MOST_WORDS) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text,
    }
}
