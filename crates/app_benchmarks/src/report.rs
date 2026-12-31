use std::{env::consts::ARCH, fmt::Write as _, thread};

use pitaya::measure::Measurement;
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

use crate::vaults::{VaultKind, VaultSize};

const MEGABYTE: f64 = 1_000_000.;
const GIBIBYTE: f64 = 1_073_741_824.;
const UNKNOWN: &str = "not known";

/// One vault, with sync or without.
pub struct Case {
    pub kind: VaultKind,
    pub size: VaultSize,
    /// The start that had to read every note. Only the vault without sync has one.
    pub first: Option<Measurement>,
    pub again: Vec<Measurement>,
}

impl Case {
    fn name(&self) -> String {
        let sync = if self.first.is_some() { "off" } else { "on" };
        format!("| {} | {sync} |", self.kind)
    }

    fn all(&self, times: fn(&Measurement) -> &[f64]) -> Vec<f64> {
        self.again.iter().flat_map(times).copied().collect()
    }

    fn mean(&self, value: fn(&Measurement) -> f64) -> f64 {
        self.again.iter().map(value).sum::<f64>() / self.again.len() as f64
    }

    fn median(&self, value: fn(&Measurement) -> f64) -> f64 {
        quantile(self.again.iter().map(value).collect(), 0.5)
    }
}

fn quantile(mut values: Vec<f64>, part: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let last = values.len().saturating_sub(1);
    let index = (last as f64 * part).round() as usize;
    values.get(index).copied().unwrap_or(f64::NAN)
}

/// The computer, without what tells whose it is: people publish the report.
fn system_rows() -> Vec<String> {
    let system = System::new_with_specifics(
        RefreshKind::new()
            .with_cpu(CpuRefreshKind::new())
            .with_memory(MemoryRefreshKind::new().with_ram()),
    );
    let name = System::long_os_version().unwrap_or_else(|| UNKNOWN.to_owned());
    let kernel = System::kernel_version().unwrap_or_else(|| UNKNOWN.to_owned());
    let processor = system.cpus().first().map(|cpu| cpu.brand().trim());
    let processor = processor.filter(|brand| !brand.is_empty());
    let cores = thread::available_parallelism().map_or(0, usize::from);
    vec![
        format!("| System | {} |", name.trim()),
        format!("| Kernel | {kernel} |"),
        format!("| Processor | {}, {ARCH} |", processor.unwrap_or(UNKNOWN)),
        format!("| Cores | {cores} |"),
        format!(
            "| Memory | {:.1} GiB |",
            system.total_memory() as f64 / GIBIBYTE
        ),
    ]
}

pub struct Report {
    /// The app came in a package, and not with this program.
    pub is_packaged: bool,
    pub commit: Option<String>,
    pub cases: Vec<Case>,
}

impl Report {
    pub fn markdown(&self) -> String {
        let mut lines = self.head();
        lines.extend(result_lines(&self.cases));
        lines.join("\n")
    }

    fn head(&self) -> Vec<String> {
        let run = self.cases.iter().find_map(|case| case.first.as_ref());
        let version = run.map_or(UNKNOWN, |run| &run.version);
        let program = if self.is_packaged {
            "the packaged app"
        } else {
            "built for this measurement"
        };
        let build = match run {
            Some(run) if run.is_optimized => "optimized",
            _ => "not optimized",
        };
        let mut lines = vec![
            format!("# Benchmarks of Pitaya {version}"),
            String::new(),
            "| | |".to_owned(),
            "| --- | --- |".to_owned(),
            format!("| Version | {version} |"),
            format!("| Commit | {} |", self.commit.as_deref().unwrap_or(UNKNOWN)),
            format!("| Program | {program}, {build} |"),
        ];
        lines.extend(system_rows());
        lines.push(String::new());
        lines
    }
}

fn result_lines(cases: &[Case]) -> Vec<String> {
    let mut lines = vec![
        "## Vaults".to_owned(),
        String::new(),
        "| Vault | Notes | Text (MB) | First start until ready (s) |".to_owned(),
        "| --- | ---: | ---: | ---: |".to_owned(),
    ];
    for case in cases {
        if let Some(first) = &case.first {
            let VaultSize { notes, bytes } = case.size;
            lines.push(format!(
                "| {} | {notes} | {:.1} | {:.2} |",
                case.kind,
                bytes as f64 / MEGABYTE,
                first.ready / 1_000.
            ));
        }
    }
    lines.extend([
        String::new(),
        "## Memory (MB)".to_owned(),
        String::new(),
        "| Vault | Sync | Idle, mean | After use, mean | Peak |".to_owned(),
        "| --- | --- | ---: | ---: | ---: |".to_owned(),
    ]);
    for case in cases {
        let peak = case.again.iter().map(|run| run.peak_memory).max();
        lines.push(format!(
            "{} {:.0} | {:.0} | {:.0} |",
            case.name(),
            case.mean(|run| run.idle_memory) / MEGABYTE,
            case.mean(|run| run.used_memory) / MEGABYTE,
            peak.unwrap_or_default() as f64 / MEGABYTE
        ));
    }
    lines.extend([
        String::new(),
        "## Speed (ms)".to_owned(),
        String::new(),
        "The first two are medians. The others are median / 95th percentile.".to_owned(),
        String::new(),
        "| Vault | Sync | Open the vault | Ready | Open a note | Search | Scroll | Keystroke |"
            .to_owned(),
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |".to_owned(),
    ]);
    for case in cases {
        let mut line = format!(
            "{} {:.0} | {:.0} |",
            case.name(),
            case.median(|run| run.opened),
            case.median(|run| run.ready)
        );
        for times in [
            case.all(|run| &run.open_note),
            case.all(|run| &run.search),
            case.all(|run| &run.scroll),
            case.all(|run| &run.keystroke),
        ] {
            let (median, slow) = (quantile(times.clone(), 0.5), quantile(times, 0.95));
            write!(line, " {median:.1} / {slow:.1} |").ok();
        }
        lines.push(line);
    }
    lines.push(String::new());
    lines
}
