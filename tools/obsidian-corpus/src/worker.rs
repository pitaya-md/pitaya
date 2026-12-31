//! Runs one plugin in this process. The parent starts a process for each plugin, so that a crash of
//! the engine costs one result.

use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    time::{Duration, Instant},
};

use plugin_host::{FormFactor, Manifest, PluginError, VaultPath};

use crate::{
    Error, checks,
    report::{CheckResult, Outcome, PluginReport, Stage, Use},
    session::{Session, Setup},
};

/// Hermes reports most unhandled rejections two seconds after they happen.
const SETTLE_AFTER_ENABLE: Duration = Duration::from_millis(2_500);
const SETTLE: Duration = Duration::from_millis(400);
const SETTLE_AFTER_USE: Duration = Duration::from_millis(60);

const PLAIN_BLOCKS: &[(&str, &str)] = &[
    ("heading", "# Plain"),
    ("text", "See [[Projects/Plan|the plan]] and **more**."),
    ("callout", "> [!tip] Read\n> With [[Welcome]]."),
    ("picture", "![[Assets/pixel.svg|300]]"),
    ("table", "| A | B |\n| - | - |\n| 1 | 2 |"),
    ("list", "- One\n- [ ] Two"),
    ("code", "```js\nconsole.log(1)\n```"),
];

fn outcome(result: &Result<(), PluginError>) -> Outcome {
    match result {
        Ok(()) => Outcome::Passed,
        Err(error) => Outcome::failed(error),
    }
}

pub fn run(folder: &Path, form_factor: FormFactor) -> Result<PluginReport, Error> {
    let manifest: Manifest = serde_json::from_slice(&fs::read(folder.join("manifest.json"))?)?;
    let bundle_kb = fs::metadata(folder.join("main.js"))?.len() as usize / 1024;
    let mut report = PluginReport::new(manifest.id.as_str(), &manifest.version, bundle_kb);
    let mut session = Session::start(folder, form_factor, Setup::default())?;

    let started = Instant::now();
    let loaded = session.plugin.load().wait_blocking();
    report.load_ms = started.elapsed().as_millis();
    report.load = outcome(&loaded);
    session.collect(Stage::Load);
    if loaded.is_ok() {
        let started = Instant::now();
        let enabled = session.plugin.enable().wait_blocking();
        report.enable_ms = started.elapsed().as_millis();
        report.enable = outcome(&enabled);
        session.collect(Stage::Enable);
        if enabled.is_ok() {
            use_plugin(&mut session, &mut report);
        }
    }
    let observed = session.observed;
    report.missing = observed.missing;
    report.async_failures = observed.failures;
    report.logged_errors = observed.logged_errors;
    drop(session.plugin);

    report.check = checks::of(&report.id).map(|check| {
        let error = check.run(folder, form_factor).err();
        CheckResult {
            expects: check.expects.to_owned(),
            error,
        }
    });
    Ok(report)
}

/// Runs the plugin's processors on the sample vault, and on a block of each language that it takes.
fn render_notes(session: &mut Session, report: &mut PluginReport) {
    if session.observed.processors.is_empty() {
        return;
    }
    let languages = session.observed.processors.iter();
    let blocks: String = languages
        .filter_map(|processor| processor.language.as_deref())
        .map(|language| format!("```{language}\nsample: text\n```\n\n"))
        .collect();
    for (name, text) in [("Welcome.md", None), ("Blocks.md", Some(blocks))] {
        let Ok(path) = VaultPath::parse(name) else {
            continue;
        };
        if text.is_some_and(|text| session.host.save(&path, &text).is_err()) {
            continue;
        }
        for (index, result) in session.render(&path).into_iter().enumerate() {
            report.changed_sections += usize::from(result.as_ref().is_ok_and(|it| it.changed));
            let name = format!("section {index} of {name}");
            report.sections.push(Use::new(name, result.map(drop)));
        }
    }
}

/// A picture, a callout, a table and links must stay as the application draws them, also when the
/// plugin takes a moment.
fn render_plain_note(session: &mut Session, report: &mut PluginReport) {
    if session.observed.processors.is_empty() {
        return;
    }
    let Ok(path) = VaultPath::parse("Plain.md") else {
        return;
    };
    let text: Vec<_> = PLAIN_BLOCKS.iter().map(|(_, text)| *text).collect();
    if session.host.save(&path, &text.join("\n\n")).is_err() {
        return;
    }
    let sections = session.host.show(&path);
    let mut changed = BTreeSet::new();
    for (section, (name, _)) in sections.iter().zip(PLAIN_BLOCKS) {
        let rendered = session.plugin.render_section(section).wait_blocking();
        if rendered.is_ok_and(|rendered| rendered.changed) {
            changed.insert((*name).to_owned());
        }
    }
    session.settle(Stage::Sections, SETTLE);
    for id in std::mem::take(&mut session.observed.changed_sections) {
        let place = sections.iter().position(|section| section.id == id);
        if let Some((name, _)) = place.and_then(|place| PLAIN_BLOCKS.get(place)) {
            changed.insert(format!("{name} (later)"));
        }
    }
    report.changed_plain_blocks = changed.into_iter().collect();
}

fn use_plugin(session: &mut Session, report: &mut PluginReport) {
    session.tell_what_is_open();
    session.settle(Stage::Enable, SETTLE_AFTER_ENABLE);
    render_plain_note(session, report);

    report.settings = match session.plugin.open_settings().wait_blocking() {
        Ok(Some(_)) => Outcome::Passed,
        Ok(None) => Outcome::Absent,
        Err(error) => Outcome::failed(&error),
    };
    session.settle(Stage::Settings, SETTLE);
    report.dom_nodes = session.read(plugin_host::dom::Document::len);
    let _ = session.plugin.close_settings().wait_blocking();

    for view_type in session.observed.views.clone() {
        let result = session.open_view(&view_type);
        session.settle(Stage::Views, SETTLE_AFTER_USE);
        report.views.push(Use::new(view_type, result.map(drop)));
    }
    for command in session.observed.commands.clone() {
        let result = session.plugin.run_command(&command.id).wait_blocking();
        session.settle(Stage::Commands, SETTLE_AFTER_USE);
        let result = result.map(drop).map_err(|error| error.to_string());
        report.commands.push(Use::new(command.id, result));
        if session.plugin.stop_reason().is_some() {
            break;
        }
    }
    session.settle(Stage::Commands, SETTLE);
    if session.plugin.stop_reason().is_none() {
        render_notes(session, report);
        session.settle(Stage::Sections, SETTLE);
    }
    report.disable = outcome(&session.plugin.disable().wait_blocking());
    session.settle(Stage::Disable, SETTLE);
}
