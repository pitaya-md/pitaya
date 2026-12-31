/// The cells of one line, as text for a reader.
pub type CsvRow = Vec<String>;

/// Writes rows as RFC 4180 describes, with the mark of UTF-8 that Excel needs to read other letters
/// than those of English.
pub fn csv(rows: &[CsvRow]) -> String {
    let mut text = String::from("\u{feff}");
    for row in rows {
        for (index, cell) in row.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            write_cell(cell, &mut text);
        }
        text.push_str("\r\n");
    }
    text
}

/// A spreadsheet runs a cell as a formula by how it starts, also in quotes. An apostrophe in front
/// makes it text.
fn write_cell(cell: &str, text: &mut String) {
    let guard = if may_run(cell) { "'" } else { "" };
    if cell.contains(['"', ',', ';', '\t', '\n', '\r']) {
        text.push('"');
        text.push_str(guard);
        text.push_str(&cell.replace('"', "\"\""));
        text.push('"');
    } else {
        text.push_str(guard);
        text.push_str(cell);
    }
}

fn may_run(cell: &str) -> bool {
    let start = cell.trim_start();
    start.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']) && !is_number(cell)
}

/// Whether the cell is only a number such as `-12.5`, `+3` or `-1,5e3`.
fn is_number(cell: &str) -> bool {
    let digits = cell.strip_prefix(['+', '-']).unwrap_or(cell);
    digits.starts_with(|first: char| first.is_ascii_digit())
        && digits.replacen(',', ".", 1).parse::<f64>().is_ok()
}
