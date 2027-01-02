use std::path::{Path, PathBuf};

use gpui::{App, AppContext, Context, SharedString, Task, Window};
use language::tr;
use search::{CancelToken, Candidate, FuzzyMatch, FuzzySet};
use ui::{IconName, ListRow};

use crate::{
    actions::OpenRecentVault,
    app_state::AppStore,
    picker::{Picker, PickerDelegate},
    shell::SwitchHere,
};

/// The vaults that were open before, without the one of the window.
pub(crate) struct VaultDelegate {
    vaults: Vec<PathBuf>,
}

pub(crate) struct VaultMatch {
    path: PathBuf,
    name: String,
    marked: FuzzyMatch,
    is_missing: bool,
}

impl VaultDelegate {
    pub fn new(current: &Path, cx: &App) -> Self {
        let vaults = AppStore::state(cx).vaults.iter();
        let others = vaults.map(|vault| vault.path.clone());
        Self {
            vaults: others.filter(|path| path != current).collect(),
        }
    }
}

fn find(query: &str, vaults: &[PathBuf]) -> Vec<VaultMatch> {
    let names: Vec<_> = vaults.iter().map(|path| name(path)).collect();
    let set: FuzzySet = names.iter().cloned().map(Candidate::label).collect();
    let latest: Vec<_> = (0..vaults.len()).collect();
    let found = set.search(query, &latest, vaults.len(), &CancelToken::new());
    let found = found.unwrap_or_default().into_iter();
    let matches = found.map(|marked| VaultMatch {
        path: vaults[marked.index].clone(),
        name: names[marked.index].clone(),
        is_missing: !vaults[marked.index].is_dir(),
        marked,
    });
    matches.collect()
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl PickerDelegate for VaultDelegate {
    type Match = VaultMatch;

    fn placeholder(&self) -> SharedString {
        tr!("Switch to a vault").into()
    }

    fn empty_text(&self, _: &str, _: &App) -> SharedString {
        if self.vaults.is_empty() {
            tr!("No other vault was open yet").into()
        } else {
            tr!("No vault has this name").into()
        }
    }

    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<VaultMatch>> {
        let vaults = self.vaults.clone();
        cx.background_spawn(async move { find(&query, &vaults) })
    }

    fn row(&self, index: usize, found: &VaultMatch) -> ListRow {
        let folder = found.path.parent().unwrap_or(Path::new(""));
        let detail = if found.is_missing {
            tr!("The folder is not there").to_string()
        } else {
            folder.display().to_string()
        };
        ListRow::new(index, found.name.clone())
            .icon(IconName::Folder)
            .highlights(found.marked.ranges.clone())
            .detail(detail, Vec::new())
    }

    /// Opens the vault in its own window.
    fn choose(&mut self, found: &VaultMatch, window: &mut Window, cx: &mut App) {
        if !found.is_missing {
            window.dispatch_action(Box::new(OpenRecentVault(found.path.clone())), cx);
        }
    }

    /// Opens the vault in the place of the one that shows.
    fn choose_aside(&mut self, found: &VaultMatch, window: &mut Window, cx: &mut App) {
        if !found.is_missing {
            window.dispatch_action(Box::new(SwitchHere(found.path.clone())), cx);
        }
    }
}
