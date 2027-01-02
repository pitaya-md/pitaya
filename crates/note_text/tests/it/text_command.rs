use note_text::TextCommand;

#[test]
fn a_name_is_found_with_and_without_its_accents() {
    for (typed, command) in [
        ("equação", TextCommand::InlineFormula),
        ("equacao", TextCommand::InlineFormula),
        ("ÊNFASE", TextCommand::Italic),
        ("italico", TextCommand::Italic),
        ("citação", TextCommand::Quote),
    ] {
        let found = TextCommand::search(typed);
        assert_eq!(found.first().map(|(found, _)| *found), Some(command));
    }
}
