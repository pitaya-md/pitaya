use std::{ops::Range, sync::Arc};

use plugin_host::{Plugin, VaultPath};
use text::Snapshot;

/// Plugins do not fold a longer note.
pub const LONGEST_FOLDED_NOTE: usize = 1024 * 1024;

/// What a plugin folds in a note. `None` when the plugin fails.
pub async fn find_folds(
    plugin: &Arc<Plugin>,
    path: &VaultPath,
    text: &Snapshot,
) -> Option<Vec<Range<usize>>> {
    let source = text.to_string();
    let mut folds = Vec::new();
    let mut from_line = Some(1);
    while let Some(line) = from_line {
        let found = match plugin.find_folds(path, &source, line).wait().await {
            Ok(found) => found,
            Err(error) => {
                log::warn!("{} did not fold a note: {error}", plugin.id());
                return None;
            }
        };
        let lines = found.folds.into_iter();
        folds.extend(lines.filter_map(|(first, last)| {
            let is_inside = 1 <= first && first < last && last <= text.line_count();
            is_inside.then(|| text.line_range(first - 1).end..text.line_range(last - 1).end)
        }));
        from_line = found.next.filter(|next| *next > line);
    }
    Some(folds)
}
