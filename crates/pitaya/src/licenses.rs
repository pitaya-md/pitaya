//! The licences of everything in the app. `scripts/packaging/licenses.ts` writes them into one file
//! when the app is packaged, so only an installed app has them.

use std::{
    env,
    path::{Path, PathBuf},
};

use gpui::{App, actions};
use language::tr;
use workspace::{Command, Commands, IdTaken, MenuName};

/// From the folder of the program, in a bundle of macOS, in a package of Linux and on Windows.
const PLACES: [&str; 3] = [
    "../Resources/Licenses.txt",
    "../share/doc/pitaya/Licenses.txt",
    "Licenses.txt",
];

actions!(
    pitaya,
    [
        /// Shows the licences of everything in the app.
        ShowLicenses,
    ]
);

pub(crate) fn init(cx: &mut App) -> Result<(), IdTaken> {
    let program = env::current_exe().and_then(|program| program.canonicalize());
    let file = match &program {
        Ok(program) => program.parent().and_then(find),
        Err(error) => {
            log::warn!("the place of the app is not known: {error}");
            None
        }
    };
    let Some(file) = file else {
        return Ok(());
    };
    cx.on_action(move |_: &ShowLicenses, cx| cx.open_with_system(&file));
    let command =
        Command::new("help.licenses", tr!("Licenses"), ShowLicenses).menu(MenuName::Help, 1);
    Commands::register(tr!("Help"), [command], cx)
}

fn find(folder: &Path) -> Option<PathBuf> {
    let mut places = PLACES.iter().map(|place| folder.join(place));
    places.find(|place| place.is_file())
}
