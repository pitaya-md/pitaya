use serde_json::{Value, json};

/// How an agent starts Pitaya. It holds no secret: whoever can start the app can read the files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    /// Letters, digits and hyphens only.
    pub name: String,
    pub command: String,
    pub arguments: Vec<String>,
}

/// Nothing when a shell of Windows would read a part of the word as its own even between quotes. The
/// person may paste it in PowerShell, which also takes curly quotes for straight ones, or in `cmd`.
pub(crate) fn quoted(word: &str, is_windows: bool) -> Option<String> {
    let is_plain = |letter: char| letter.is_alphanumeric() || "-_./:".contains(letter);
    if word.chars().all(is_plain) {
        return Some(word.to_owned());
    }
    if !is_windows {
        return Some(format!("'{}'", word.replace('\'', r"'\''")));
    }
    let is_read = |letter: char| "$`%\"“”„".contains(letter) || letter.is_control();
    let is_safe = !word.contains(is_read) && !word.ends_with('\\');
    is_safe.then(|| format!("\"{word}\""))
}

impl Server {
    /// What to run in a terminal, where `add` is the command of the agent that adds a server. Nothing
    /// when a path cannot be in a command.
    pub(crate) fn command_line(&self, add: &str) -> Option<String> {
        self.command_line_for(add, cfg!(windows))
    }

    fn command_line_for(&self, add: &str, is_windows: bool) -> Option<String> {
        let start = format!("{add} {} --", self.name);
        let words = std::iter::once(&self.command).chain(&self.arguments);
        let words = words.map(|word| quoted(word, is_windows));
        let words: Option<Vec<_>> = std::iter::once(Some(start)).chain(words).collect();
        Some(words?.join(" "))
    }

    /// The lines for the settings of an agent, which has its servers under `key`.
    pub(crate) fn json(&self, key: &str) -> String {
        let server = json!({ "command": self.command, "args": self.arguments });
        let servers = json!({ key: { &self.name: server } });
        format!("{servers:#}")
    }

    /// Whether the settings of an agent already start this server.
    pub(crate) fn is_in(&self, settings: &Value) -> bool {
        settings["command"] == self.command && settings["args"] == json!(self.arguments)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const ADD: &str = "codex mcp add";

    fn command_line(vault: &str, is_windows: bool) -> Option<String> {
        let server = Server {
            name: "pitaya-notes".to_owned(),
            command: "/opt/Pitaya/pitaya".to_owned(),
            arguments: ["mcp", "--vault", vault].map(str::to_owned).to_vec(),
        };
        server.command_line_for(ADD, is_windows)
    }

    #[test]
    fn a_path_cannot_break_out_of_the_command() {
        let folder = "/home/lia/Caderno da Lia's; rm $(x)";
        assert_eq!(
            command_line(folder, false).unwrap(),
            format!(
                r"{ADD} pitaya-notes -- /opt/Pitaya/pitaya mcp --vault '/home/lia/Caderno da Lia'\''s; rm $(x)'"
            )
        );
        assert_eq!(command_line(folder, true), None);
        let plain = command_line(r"C:\Notas da Lia", true).unwrap();
        assert!(plain.ends_with(r#"--vault "C:\Notas da Lia""#));
        assert_eq!(command_line("C:\\%PATH%", true), None);
        assert_eq!(command_line("C:\\a” b", true), None);
    }
}
