use std::collections::{HashMap, HashSet};

use vault::{FileName, VaultPath};

/// Room for a number and an ending within the 255 bytes that a disk gives a name.
const MOST_BYTES: usize = 200;
const LONGEST_ENDING: usize = 20;

/// A name for a file or a folder that every system takes, and that a link can hold.
pub fn portable(title: &str) -> String {
    let mut name = String::new();
    let mut characters = title.trim().chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            ':' if characters.peek().is_some_and(|next| next.is_whitespace()) => {
                name.push_str(" -");
            }
            '/' | '\\' | ':' | '|' => name.push('-'),
            '[' => name.push('('),
            ']' => name.push(')'),
            '<' | '>' | '"' | '?' | '*' | '#' | '^' => {}
            character if character.is_control() => name.push(' '),
            character => name.push(character),
        }
    }
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = name.floor_char_boundary(MOST_BYTES);
    // A name that begins with a dot is hidden.
    let name = name[..end].trim_end_matches(['.', ' ']);
    let name = name.trim_start_matches(['.', ' ']);
    match name {
        "" => "Untitled".to_owned(),
        name if FileName::parse(name).is_ok() => name.to_owned(),
        // What is left is a name that Windows keeps for itself, such as `CON`.
        name => match name.split_once('.') {
            Some((device, rest)) => format!("{device}_.{rest}"),
            None => format!("{name}_"),
        },
    }
}

/// The name of a file and its ending, both [`portable`].
pub fn file_name(name: &str) -> (String, String) {
    match name.rsplit_once('.') {
        Some((stem, ending)) if ending.len() <= LONGEST_ENDING && !stem.is_empty() => {
            (portable(stem), format!(".{}", portable(ending)))
        }
        _ => (portable(name), String::new()),
    }
}

/// The names that are given already. Two that differ only in case are one name on many disks.
#[derive(Default)]
pub struct Names {
    taken: HashSet<String>,
    /// The last number that a name got, by its path without one.
    numbers: HashMap<String, usize>,
}

impl Names {
    /// Keeps a name that exists already from being given.
    pub(crate) fn keep(&mut self, path: &VaultPath) {
        self.taken.insert(path.as_str().to_lowercase());
    }

    /// The path, with a number when its name is taken.
    pub(crate) fn take_path(&mut self, path: VaultPath) -> VaultPath {
        let parent = path.parent().unwrap_or_else(VaultPath::root);
        let (stem, _) = path.split_extension();
        let ending = path.name().strip_prefix(stem).unwrap_or_default();
        self.take(&parent, stem, &[ending]).unwrap_or(path)
    }

    /// The path of a name in `folder` with the first of `endings`. It gets a number when the name is
    /// taken with any of them.
    pub fn take(&mut self, folder: &VaultPath, name: &str, endings: &[&str]) -> Option<VaultPath> {
        let paths = |number: usize| {
            let name = match number {
                1 => name.to_owned(),
                number => format!("{name} {number}"),
            };
            let paths = endings.iter().map(|ending| {
                let name = FileName::parse(&format!("{name}{ending}")).ok()?;
                let path = folder.join(&name);
                let key = path.as_str().to_lowercase();
                Some((path, key))
            });
            paths.collect::<Option<Vec<_>>>()
        };
        let first = paths(1)?;
        let (_, name) = first.first()?;
        let last = self.numbers.entry(name.clone()).or_default();
        loop {
            *last += 1;
            let paths = paths(*last)?;
            if paths.iter().all(|(_, key)| !self.taken.contains(key)) {
                let (paths, keys): (Vec<_>, Vec<_>) = paths.into_iter().unzip();
                self.taken.extend(keys);
                return paths.into_iter().next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_become_names_that_every_system_takes() {
        for (title, name) in [
            ("Meeting: Bob / Ana", "Meeting - Bob - Ana"),
            ("10:30", "10-30"),
            ("[Draft] *What?* #1", "(Draft) What 1"),
            (" ... ", "Untitled"),
            (".hidden.", "hidden"),
            ("con", "con_"),
            ("NUL.txt", "NUL_.txt"),
            ("One\nline", "One line"),
        ] {
            assert_eq!(portable(title), name);
            assert!(FileName::parse(name).is_ok());
        }
        let long = portable(&"é".repeat(300));
        assert!(FileName::parse(&long).is_ok() && long.len() <= MOST_BYTES);
    }
}
