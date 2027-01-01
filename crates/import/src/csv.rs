/// The records of a CSV file, all as long as the first.
pub fn csv_records(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut cell = String::new();
    let mut is_quoted = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' if is_quoted && characters.peek() == Some(&'"') => {
                characters.next();
                cell.push('"');
            }
            '"' if is_quoted => is_quoted = false,
            '"' if cell.is_empty() => is_quoted = true,
            ',' if !is_quoted => record.push(std::mem::take(&mut cell)),
            '\n' if !is_quoted => {
                record.push(std::mem::take(&mut cell));
                records.push(std::mem::take(&mut record));
            }
            character => cell.push(character),
        }
    }
    if !cell.is_empty() || !record.is_empty() {
        record.push(cell);
        records.push(record);
    }
    let width = records.first().map_or(0, Vec::len);
    for record in &mut records {
        record.resize(width, String::new());
        for cell in record {
            cell.truncate(cell.trim_end().len());
        }
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_keep_commas_and_lines_in_a_cell() {
        let text = "\u{feff}Name,\"A, b\"\r\n\"One \"\"1\"\"\",\"x\r\n\r\ny\"\r\nTwo\r\n";
        let expected = vec![
            vec!["Name", "A, b"],
            vec!["One \"1\"", "x\n\ny"],
            vec!["Two", ""],
        ];
        assert_eq!(csv_records(text), expected);
    }
}
