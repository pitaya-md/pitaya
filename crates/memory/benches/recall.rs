//! `cargo bench -p memory -- [memories] [notes]`
//!
//! Makes a vault, then measures calls in this process and whole new processes, which open the
//! vault and load the index first. The files stay in the cache of the operating system.

use std::{
    env, fs,
    path::Path,
    process::Command,
    time::{Duration, Instant, SystemTime},
};

use memory::{
    Access, AgentId, Grant, MemoryId, Mode, Reach,
    recall::{Budget, Draft, Recall, Request},
};
use vault::{Vault, VaultPath};

const COLD_RUNS: usize = 9;
const WARM_RUNS: usize = 200;
const SYLLABLES: &[&str] = &[
    "ba", "ca", "con", "da", "de", "dor", "e", "fa", "gra", "in", "la", "lo", "ma", "men", "mi",
    "na", "no", "o", "per", "pro", "qua", "re", "ri", "sa", "si", "so", "ta", "te", "tra", "vi",
];
const COMMON: &[&str] = &[
    "the", "a", "de", "que", "is", "para", "with", "note", "project", "not", "uma", "and", "sync",
    "editor", "server", "arquivo",
];

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % limit as u64) as usize
    }

    /// Few words are common and most are rare, as in real text.
    fn word(&mut self) -> String {
        if self.below(10) < 4 {
            return COMMON[self.below(COMMON.len())].to_owned();
        }
        let rank = self.below(300) * self.below(300) + self.below(300);
        let mut word = String::new();
        let mut rest = rank + SYLLABLES.len();
        while rest > 0 {
            word.push_str(SYLLABLES[rest % SYLLABLES.len()]);
            rest /= SYLLABLES.len();
        }
        word
    }

    fn sentence(&mut self) -> String {
        let length = 6 + self.below(14);
        let words: Vec<String> = (0..length).map(|_| self.word()).collect();
        format!("{}.", words.join(" "))
    }

    fn paragraphs(&mut self, count: usize) -> String {
        let mut text = String::new();
        for number in 0..count {
            if number % 3 == 0 {
                text.push_str(&format!("## {} {}\n\n", self.word(), self.word()));
            }
            for _ in 0..1 + self.below(5) {
                text.push_str(&self.sentence());
                text.push(' ');
            }
            text.push_str("\n\n");
        }
        text
    }
}

fn path(path: &str) -> VaultPath {
    VaultPath::parse(path).expect("a valid path")
}

fn access_to(folders: &[&str]) -> Access {
    let folders = folders.iter().map(|folder| path(folder)).collect();
    let grant = Grant::new(Mode::Read, Reach::These(folders));
    let agent = AgentId::parse("codex").expect("a valid id");
    Access::new(agent, path("Memory"), grant).expect("ordinary folders")
}

fn access() -> Access {
    access_to(&["Notes"])
}

fn budget() -> Budget {
    Budget::new(800).expect("above the minimum")
}

fn make_vault(root: &Path, memories: usize, notes: usize) -> std::io::Result<()> {
    let mut random = Random(1);
    fs::create_dir_all(root.join("Memory"))?;
    for number in 0..memories {
        let kind = ["decision", "preference", "fact", "fact", "procedure"][random.below(5)];
        let title = format!("{} {} {}", random.word(), random.word(), random.word());
        let text = format!(
            "---\nid: {}\nmemory: {kind}\nstatus: active\nproject: p{}\nagent: claude-code\n\
             created: 2026-{:02}-{:02}T10:00:00Z\nreviewed: false\n---\n\n# {title}\n\n{} {}\n",
            MemoryId::generate(),
            random.below(4),
            1 + random.below(12),
            1 + random.below(28),
            random.sentence(),
            random.sentence(),
        );
        fs::write(root.join(format!("Memory/{title} {number}.md")), text)?;
    }
    for number in 0..notes {
        let folder = root.join(format!("Notes/{}", number % 500));
        fs::create_dir_all(&folder)?;
        let length = 1 + random.below(12);
        let name = format!("{} {} {number}.md", random.word(), random.word());
        fs::write(folder.join(name), random.paragraphs(length))?;
    }
    Ok(())
}

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |share: usize| times[(times.len() - 1) * share / 100].as_secs_f64() * 1e3;
    println!(
        "{name:<34} p50 {:8.2} ms   p95 {:8.2} ms   min {:8.2}   max {:8.2}   n {}",
        at(50),
        at(95),
        at(0),
        at(100),
        times.len()
    );
}

fn timed<T>(times: &mut Vec<Duration>, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = work();
    times.push(start.elapsed());
    result
}

/// What an agent's new process does before and during its first question.
fn cold(root: &str, call: &str, query: &str) {
    let start = Instant::now();
    let (vault, _events) = Vault::open(root).expect("the vault opens");
    let opened = start.elapsed();
    let mut recall = Recall::new(vault);
    let answer = match call {
        "recall" => recall.recall(&access(), &Request::new(query, budget())),
        _ => recall.briefing(&access(), Some("p1"), budget()),
    }
    .expect("an answer");
    assert!(!answer.passages.is_empty());
    println!(
        "{} {}",
        opened.as_micros(),
        (start.elapsed() - opened).as_micros()
    );
}

fn load_average() -> String {
    let output = Command::new("uptime").output().expect("uptime runs");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).filter(|a| a != "--bench").collect();
    if let [mode, root, call, query] = arguments.as_slice()
        && mode == "cold"
    {
        return cold(root, call, query);
    }
    let count = |index: usize, default| {
        let given = arguments.get(index).and_then(|text| text.parse().ok());
        given.unwrap_or(default)
    };
    let (memories, notes) = (count(0, 5_000), count(1, 50_000));
    let folder = tempfile::tempdir().expect("a temporary folder");
    let root = folder.path().to_str().expect("a UTF-8 path").to_owned();
    make_vault(folder.path(), memories, notes).expect("the vault is written");
    println!("{memories} memories, {notes} notes\n{}", load_average());

    let mut random = Random(2);
    let queries: Vec<String> = (0..WARM_RUNS)
        .map(|_| (0..5).map(|_| random.word()).collect::<Vec<_>>().join(" "))
        .collect();
    {
        let (vault, _events) = Vault::open(&root).expect("the vault opens");
        let mut recall = Recall::new(vault.clone());
        let mut times = Vec::new();
        timed(&mut times, || recall.refresh(&access())).expect("the index is built");
        report("first build", times);
        let index = folder.path().join(".pitaya/cache/memory");
        for file in fs::read_dir(index).expect("the index is there").flatten() {
            let bytes = file.metadata().map_or(0, |metadata| metadata.len());
            println!("  {:?} {} KB", file.file_name(), bytes / 1024);
        }

        let mut times = Vec::new();
        let mut found = 0;
        for query in &queries {
            let request = Request::new(query.clone(), budget());
            let answer = timed(&mut times, || recall.recall(&access(), &request));
            let answer = answer.expect("an answer");
            assert!(answer.tokens <= budget().tokens());
            found += answer.passages.len();
        }
        report("recall, warm", times);
        println!("  {found} passages in {} answers", queries.len());

        let mut times = Vec::new();
        for _ in 0..WARM_RUNS {
            let answer = timed(&mut times, || {
                recall.briefing(&access(), Some("p1"), budget())
            });
            assert!(!answer.expect("an answer").passages.is_empty());
        }
        report("briefing, warm", times);

        let mut times = Vec::new();
        for query in &queries {
            let text = random.sentence();
            let draft = Draft {
                title: query,
                text: &text,
                project: None,
            };
            timed(&mut times, || recall.similar(&access(), &draft)).expect("a list");
        }
        report("similar, warm", times);

        let mut times = Vec::new();
        for (number, query) in queries.iter().take(20).enumerate() {
            let text = format!(
                "---\nid: {}\nmemory: fact\n---\n\n{query}\n",
                MemoryId::generate()
            );
            let new = path(&format!("Memory/new {number}.md"));
            vault.create(&new, text).expect("a new memory");
            timed(&mut times, || recall.refresh(&access())).expect("the index is stored");
        }
        report("refresh after a new memory", times);

        let mut times = Vec::new();
        timed(&mut times, || {
            recall.upkeep(&access(), SystemTime::now().try_into().expect("a time"))
        })
        .expect("the lists");
        report("upkeep", times);
    }

    let program = env::current_exe().expect("this program");
    for call in ["recall", "briefing"] {
        let (mut opening, mut answering, mut whole) = (Vec::new(), Vec::new(), Vec::new());
        for query in queries.iter().take(COLD_RUNS) {
            let mut command = Command::new(&program);
            command.args(["cold", &root, call, query]);
            let output = timed(&mut whole, || command.output()).expect("the process runs");
            assert!(output.status.success(), "{output:?}");
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            let times: Vec<u64> = text.split_whitespace().flat_map(str::parse).collect();
            opening.push(Duration::from_micros(times[0]));
            answering.push(Duration::from_micros(times[1]));
        }
        report(&format!("{call}, new process, vault opens"), opening);
        report(&format!("{call}, new process, answers"), answering);
        report(&format!("{call}, new process, all"), whole);
    }
    println!("{}", load_average());
}
