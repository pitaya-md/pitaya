use unicode_normalization::char::decompose_canonical;

pub(crate) fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    fold_into(text, &mut folded);
    folded
}

pub(crate) fn fold_into(text: &str, folded: &mut String) {
    for character in text.chars() {
        fold_char(character, |c| folded.push(c));
    }
}

pub(crate) fn fold_char(character: char, mut emit: impl FnMut(char)) {
    if character.is_ascii() {
        emit(character.to_ascii_lowercase());
        return;
    }
    for lower in character.to_lowercase() {
        strip_marks(lower, &mut emit);
    }
}

pub(crate) fn strip_marks(character: char, mut emit: impl FnMut(char)) {
    if character.is_ascii() {
        emit(character);
        return;
    }
    decompose_canonical(character, |part| match part {
        '\u{300}'..='\u{36f}' => {}
        'ø' => emit('o'),
        'Ø' => emit('O'),
        'đ' => emit('d'),
        'Đ' => emit('D'),
        'ł' => emit('l'),
        'Ł' => emit('L'),
        'ı' => emit('i'),
        'ß' => "ss".chars().for_each(&mut emit),
        'æ' => "ae".chars().for_each(&mut emit),
        'œ' => "oe".chars().for_each(&mut emit),
        'Æ' => "Ae".chars().for_each(&mut emit),
        'Œ' => "Oe".chars().for_each(&mut emit),
        other => emit(other),
    });
}
