//! The numbers of the showcase, as a note that it opens at the end.

use std::{fmt::Write as _, thread};

use pitaya::measure::Measurement;
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

const MEGABYTE: f64 = 1_000_000.;
const GIBIBYTE: f64 = 1_073_741_824.;

pub struct Live {
    /// From the key in the sidebar to the frame with the note, in milliseconds.
    pub opened: Vec<f64>,
    /// How long it took to open all of them, with the way of the pointer, in milliseconds.
    pub time: f64,
}

fn quantile(values: &[f64], part: f64) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    let last = values.len().saturating_sub(1);
    let index = (last as f64 * part).round() as usize;
    values.get(index).copied().unwrap_or(f64::NAN)
}

/// The computer, without what tells whose it is: people publish the report.
fn computer() -> String {
    let system = System::new_with_specifics(
        RefreshKind::new()
            .with_cpu(CpuRefreshKind::new())
            .with_memory(MemoryRefreshKind::new().with_ram()),
    );
    let name = System::long_os_version().unwrap_or_default();
    let processor = system.cpus().first().map(|cpu| cpu.brand().trim());
    let processor = processor.filter(|brand| !brand.is_empty());
    let cores = thread::available_parallelism().map_or(0, usize::from);
    let memory = system.total_memory() as f64 / GIBIBYTE;
    format!(
        "{}, {cores} cores, {memory:.0} GB, {}",
        processor.unwrap_or(std::env::consts::ARCH),
        name.trim()
    )
}

pub fn write(measured: &Measurement, live: &Live, notes: usize) -> String {
    let middle = |times: &[f64]| format!("{:.1} ms", quantile(times, 0.5));
    let whole = |time: f64| format!("{time:.0} ms");
    let (seen, before) = ("live, as you just saw", "before the recording");
    let rows = [
        (
            "From the key to the note",
            whole(quantile(&live.opened, 0.5)),
            seen,
        ),
        (
            "The slowest of them",
            whole(quantile(&live.opened, 1.)),
            seen,
        ),
        ("Start of the app", whole(measured.opened), before),
        ("Open a note", middle(&measured.open_note), before),
        ("Search every note", middle(&measured.search), before),
        ("Press a key", middle(&measured.keystroke), before),
        ("Scroll by a step", middle(&measured.scroll), before),
        (
            "Memory",
            format!("{:.0} MB", measured.used_memory / MEGABYTE),
            before,
        ),
    ];
    let build = match measured.is_optimized {
        true => "test build",
        false => "build without optimization",
    };
    let mut note = format!(
        "{} notes in {:.1} seconds, one after the other.\n\n\
         | | | Measured |\n| --- | ---: | --- |\n",
        live.opened.len(),
        live.time / 1_000.,
    );
    for (name, value, when) in rows {
        writeln!(note, "| {name} | **{value}** | {when} |").ok();
    }
    write!(
        note,
        "\nTimes are medians. Live, formulas and pictures can follow the text by a moment. Before the \
         recording there is no window, so those times leave out the screen.\n\n\
         Pitaya {}, {build}, on this vault of {notes} notes. {}.\n",
        measured.version,
        computer()
    )
    .ok();
    note
}
