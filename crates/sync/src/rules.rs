use indexmap::IndexSet;
use rustc_hash::FxBuildHasher;
use serde::{Deserialize, Serialize};

use crate::text::{is_js_whitespace, nfc};

const IGNORED_FILE_NAMES: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];
const IMAGE_EXTENSIONS: [&str; 13] = [
    "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "tif", "tiff", "heic", "heif", "ico", "svg",
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncPreferences {
    pub sync_settings: bool,
    pub sync_hotkeys: bool,
    pub sync_workspace: bool,
    pub sync_plugin_metadata: bool,
    pub sync_theme_metadata: bool,
    pub sync_bookmarks: bool,
    pub ignore_images: bool,
    pub excluded_paths: Vec<String>,
}

impl SyncPreferences {
    pub fn normalized(mut self) -> Self {
        self.excluded_paths = self
            .excluded_paths
            .iter()
            .filter_map(|pattern| normalize_pattern(pattern))
            .collect::<IndexSet<_, FxBuildHasher>>()
            .into_iter()
            .collect();
        self
    }

    /// Keeps one file or folder out of sync, and nothing with the same name in another place.
    pub fn exclude(&mut self, path: &str, is_folder: bool) {
        let pattern = normalize_pattern(&exact_pattern(path, is_folder));
        if let Some(pattern) = pattern
            && !self.excluded_paths.contains(&pattern)
        {
            self.excluded_paths.push(pattern);
        }
    }

    /// What keeps out everything with a name, such as `*.mov`, or a path that does not exist yet.
    /// Nothing for a text that names no file.
    pub fn pattern_for(name: &str) -> Option<String> {
        let pattern = normalize_pattern(name).filter(|pattern| !pattern.starts_with('#'))?;
        if !pattern.contains('/') || pattern.contains(['*', '?', '!']) {
            return Some(pattern);
        }
        // Without the last slash, a path would not cover the files of a folder made later.
        normalize_pattern(&exact_pattern(pattern.trim_matches('/'), true))
    }

    /// The file or folder that a pattern names, unless it is about more than one.
    pub fn path_in(pattern: &str) -> Option<String> {
        exact_path(pattern).filter(|path| !path.contains(['*', '?']))
    }

    /// Takes back what names exactly this file or folder. It can still be in an excluded folder or
    /// match another pattern.
    pub fn include(&mut self, path: &str) {
        let path = nfc(path);
        self.excluded_paths
            .retain(|pattern| exact_path(pattern).as_deref() != Some(&path));
    }

    /// Lets what is out of sync stay so under its new name. `moved` is everything that has another
    /// name now, folders before what is in them, as the rest of the path after `to` and whether it
    /// is a folder. Returns whether something changed.
    pub fn follow_move<'a>(
        &mut self,
        from: &str,
        to: &str,
        moved: impl IntoIterator<Item = (&'a str, bool)>,
    ) -> bool {
        if self.excluded_paths.is_empty() {
            return false;
        }
        let (from, to) = (nfc(from), nfc(to));
        let before = SyncRules::new(self.clone());
        for pattern in &mut self.excluded_paths {
            if let Some(new) = moved_pattern(pattern, &from, &to) {
                *pattern = new;
            }
        }
        // What leaves an excluded folder is meant to sync.
        let was_inside = from
            .rsplit_once('/')
            .is_some_and(|(folder, _)| before.excludes_path(folder));
        if !was_inside {
            let mut after = SyncRules::new(self.clone());
            for (rest, is_folder) in moved {
                let new = format!("{to}{rest}");
                if before.excludes_path(&format!("{from}{rest}")) && !after.excludes_path(&new) {
                    // At the start, so that the exceptions in later patterns still count.
                    self.excluded_paths
                        .insert(0, exact_pattern(&new, is_folder));
                    after = SyncRules::new(self.clone());
                }
            }
        }
        self.excluded_paths != before.preferences.excluded_paths
    }

    fn allows_config_file(&self, config_path: &str) -> bool {
        match config_path {
            "schema/properties.json" | "inbox.md" => true,
            "app.json" => self.sync_settings,
            "hotkeys.json" => self.sync_hotkeys,
            "workspace.json" => self.sync_workspace,
            "plugins.sync.json" => self.sync_plugin_metadata,
            "themes.sync.json" => self.sync_theme_metadata,
            "bookmarks.json" => self.sync_bookmarks,
            _ => config_path.starts_with("comments/") && config_path.ends_with(".json"),
        }
    }
}

/// The files in `.pitaya/` that can sync, apart from the ones in `.pitaya/comments/`.
const CONFIG_FILES: [&str; 8] = [
    ".pitaya/schema/properties.json",
    ".pitaya/inbox.md",
    ".pitaya/app.json",
    ".pitaya/hotkeys.json",
    ".pitaya/workspace.json",
    ".pitaya/plugins.sync.json",
    ".pitaya/themes.sync.json",
    ".pitaya/bookmarks.json",
];

/// Decides which vault files sync, with the exclusion patterns parsed once.
#[derive(Clone, Debug)]
pub struct SyncRules {
    preferences: SyncPreferences,
    patterns: Vec<Pattern>,
}

impl SyncRules {
    pub fn new(preferences: SyncPreferences) -> Self {
        let patterns = preferences
            .excluded_paths
            .iter()
            .filter_map(|pattern| Pattern::parse(pattern))
            .collect();
        Self {
            preferences,
            patterns,
        }
    }

    /// The settings files that sync now, whether they exist or not. Each comments file below
    /// `.pitaya/comments/` syncs too, unless its note is excluded.
    pub fn config_files(&self) -> impl Iterator<Item = &'static str> {
        CONFIG_FILES
            .into_iter()
            .filter(|path| !self.ignores_file(path))
    }

    /// Whether the person keeps this file or folder of the vault out of sync.
    pub fn excludes_path(&self, relative_path: &str) -> bool {
        self.excludes(&segments(&normalize_slashes(relative_path)))
    }

    pub fn ignores_file(&self, relative_path: &str) -> bool {
        let path = normalize_slashes(relative_path);
        if path.is_empty() {
            return false;
        }
        let name = path.rsplit('/').next().unwrap_or_default();
        if IGNORED_FILE_NAMES.contains(&name) {
            return true;
        }
        match config_path(&path) {
            Some(config_path) => {
                !self.preferences.allows_config_file(config_path)
                    || commented_note(config_path)
                        .is_some_and(|note| self.excludes(&segments(note)))
            }
            None => {
                let segments = segments(&path);
                self.excludes(&segments)
                    || (self.preferences.ignore_images
                        && segments.last().is_some_and(|name| is_image_name(name)))
            }
        }
    }

    pub fn skips_folder(&self, relative_path: &str) -> bool {
        let path = normalize_slashes(relative_path);
        match config_path(&path) {
            Some("" | "schema" | "comments") => false,
            Some(config_path) => !config_path.starts_with("comments/"),
            None => self.excludes(&segments(&path)),
        }
    }

    fn excludes(&self, path: &[&str]) -> bool {
        self.patterns
            .iter()
            .rfind(|pattern| pattern.matches(path))
            .is_some_and(|pattern| !pattern.negated)
    }
}

#[derive(Clone, Debug)]
struct Pattern {
    negated: bool,
    from_root: bool,
    matches_descendants: bool,
    segments: Vec<String>,
}

impl Pattern {
    fn parse(pattern: &str) -> Option<Self> {
        let normalized = normalize_pattern(pattern)?;
        if normalized.starts_with('#') {
            return None;
        }
        let (negated, value) = match normalized.strip_prefix('!') {
            Some(value) => (true, value),
            None => (false, normalized.as_str()),
        };
        let anchored = value.starts_with('/');
        let value = value.trim_start_matches('/');
        let folder_only = value.ends_with('/');
        let value = value.trim_end_matches('/');
        if value.is_empty() {
            return None;
        }
        let has_slash = value.contains('/');
        Some(Self {
            negated,
            from_root: anchored || has_slash,
            matches_descendants: folder_only || !has_slash,
            segments: segments(value).into_iter().map(str::to_owned).collect(),
        })
    }

    fn matches(&self, path: &[&str]) -> bool {
        if path.is_empty() {
            return false;
        }
        if self.from_root {
            return self.matches_from(path);
        }
        (0..path.len()).any(|start| self.matches_from(&path[start..]))
    }

    fn matches_from(&self, path: &[&str]) -> bool {
        matches_wildcards(
            &self.segments,
            path,
            |pattern| pattern == "**",
            |pattern, segment| matches_segment(pattern, segment),
            self.matches_descendants,
        )
    }
}

fn matches_segment(pattern: &str, segment: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return pattern == segment;
    }
    let pattern: Vec<char> = pattern.chars().collect();
    let segment: Vec<char> = segment.chars().collect();
    matches_wildcards(
        &pattern,
        &segment,
        |&pattern| pattern == '*',
        |&pattern, &character| pattern == '?' || pattern == character,
        false,
    )
}

/// Matches with one level of backtracking, which is enough because only the last wildcard seen can
/// need to grow. With `allow_rest`, the pattern may match just the beginning of the items.
fn matches_wildcards<P, T>(
    pattern: &[P],
    items: &[T],
    is_wildcard: impl Fn(&P) -> bool,
    matches_item: impl Fn(&P, &T) -> bool,
    allow_rest: bool,
) -> bool {
    let mut pattern_index = 0;
    let mut item_index = 0;
    let mut retry = None;
    loop {
        match pattern.get(pattern_index) {
            None if allow_rest || item_index == items.len() => return true,
            Some(part) if is_wildcard(part) => {
                pattern_index += 1;
                retry = Some((pattern_index, item_index));
                continue;
            }
            Some(part)
                if items
                    .get(item_index)
                    .is_some_and(|item| matches_item(part, item)) =>
            {
                pattern_index += 1;
                item_index += 1;
                continue;
            }
            _ => {}
        }
        match retry {
            Some((after_wildcard, start)) if start < items.len() => {
                pattern_index = after_wildcard;
                item_index = start + 1;
                retry = Some((after_wildcard, start + 1));
            }
            _ => return false,
        }
    }
}

/// The note that a comments file quotes.
fn commented_note(config_path: &str) -> Option<&str> {
    config_path.strip_prefix("comments/")?.strip_suffix(".json")
}

/// Without the first slash, a name alone would match in every folder. Spaces at the end of a pattern
/// do not count, and the last slash protects them.
fn exact_pattern(path: &str, is_folder: bool) -> String {
    let needs_end = is_folder || path.ends_with(is_js_whitespace);
    let end = if needs_end { "/" } else { "" };
    format!("/{}{end}", nfc(path))
}

/// The path in a pattern that starts at the vault folder.
fn exact_path(pattern: &str) -> Option<String> {
    let pattern = normalize_pattern(pattern)?;
    let is_exact = !pattern.starts_with(['!', '#']) && pattern.trim_end_matches('/').contains('/');
    is_exact.then(|| pattern.trim_matches('/').to_owned())
}

/// The pattern for the new name, if it names something at or below `from`.
fn moved_pattern(pattern: &str, from: &str, to: &str) -> Option<String> {
    let pattern = normalize_pattern(pattern)?;
    let (negation, pattern) = match pattern.strip_prefix('!') {
        Some(pattern) => ("!", pattern),
        None => ("", pattern.as_str()),
    };
    let path = exact_path(pattern)?;
    let rest = path.strip_prefix(from)?;
    let end = if pattern.ends_with('/') { "/" } else { "" };
    (rest.is_empty() || rest.starts_with('/')).then(|| format!("{negation}/{to}{rest}{end}"))
}

fn normalize_pattern(pattern: &str) -> Option<String> {
    let slashed = nfc(pattern).replace('\\', "/");
    let trimmed = slashed.trim_matches(is_js_whitespace);
    let (negation, value) = match trimmed.strip_prefix('!') {
        Some(value) => ("!", value.trim_matches(is_js_whitespace)),
        None => ("", trimmed),
    };
    let value = match value.strip_prefix("./") {
        Some(rest) => rest.trim_start_matches('/'),
        None => value,
    };
    let mut normalized = String::with_capacity(negation.len() + value.len());
    normalized.push_str(negation);
    for character in value.chars() {
        if character != '/' || !normalized.ends_with('/') {
            normalized.push(character);
        }
    }
    match &normalized[negation.len()..] {
        "" | "/" => None,
        _ => Some(normalized),
    }
}

fn normalize_slashes(path: &str) -> String {
    let slashed = nfc(path).replace('\\', "/");
    slashed.trim_start_matches('/').to_owned()
}

fn segments(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| !part.is_empty()).collect()
}

/// The part of `path` below a `.pitaya` folder, at the vault root or nested.
fn config_path(path: &str) -> Option<&str> {
    if path.rsplit('/').next() == Some(".pitaya") {
        return Some("");
    }
    path.strip_prefix(".pitaya/")
        .or_else(|| path.rsplit_once("/.pitaya/").map(|(_, rest)| rest))
}

fn is_image_name(name: &str) -> bool {
    match name.rsplit_once('.') {
        None | Some(("", _)) => false,
        Some((_, extension)) => IMAGE_EXTENSIONS
            .iter()
            .any(|image| image.eq_ignore_ascii_case(extension)),
    }
}

#[cfg(test)]
pub(crate) fn pattern_matches(pattern: &str, path: &str) -> bool {
    let path = normalize_slashes(path);
    Pattern::parse(pattern).is_some_and(|pattern| pattern.matches(&segments(&path)))
}
