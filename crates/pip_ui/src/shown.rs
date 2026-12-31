/// A path for a person who decides by it. Someone else may have named it, so what nobody would see, or
/// what would turn the text around, shows as a mark.
pub(crate) fn shown(path: &str) -> String {
    let mut before = ' ';
    let show = |letter: char| {
        let joins_pictures =
            letter == '\u{200d}' && !before.is_alphanumeric() && !before.is_ascii();
        before = letter;
        match is_hidden(letter) && !joins_pictures {
            true => char::REPLACEMENT_CHARACTER,
            false => letter,
        }
    };
    path.chars().map(show).collect()
}

fn is_hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(
            letter,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_name_cannot_hide_what_it_is() {
        assert_eq!(shown("Work\u{202e}yraiD"), "Work\u{fffd}yraiD");
        assert_eq!(shown("Wo\u{200d}rk\u{200b}"), "Wo\u{fffd}rk\u{fffd}");
        for honest in ["Diário/Sono", "日記", "👩\u{200d}🚀 Ideas", "❤\u{fe0f}"] {
            assert_eq!(shown(honest), honest);
        }
    }
}
