use std::io::{self, BufRead, BufReader, Read, Take};

/// Longer than any answer of a model, so that a server cannot fill the memory.
const LONGEST_LINE: u64 = 16 * 1024 * 1024;

/// The data of server-sent events, one after the other. Each step blocks.
pub(crate) struct ServerEvents(BufReader<Take<Box<dyn Read + Send>>>);

impl ServerEvents {
    pub fn new(body: Box<dyn Read + Send>) -> Self {
        Self(BufReader::new(body.take(LONGEST_LINE)))
    }

    /// Nothing once the server closed the answer. An event that was cut is not there.
    pub fn next(&mut self) -> io::Result<Option<String>> {
        let mut data = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            self.0.get_mut().set_limit(LONGEST_LINE);
            self.0.read_line(&mut line)?;
            if !line.ends_with('\n') {
                return Ok(None);
            }
            let text = line.trim_end_matches(['\n', '\r']);
            if text.is_empty() {
                if !data.is_empty() {
                    return Ok(Some(data));
                }
            } else if let Some(more) = text.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(more.strip_prefix(' ').unwrap_or(more));
            }
        }
    }
}
