use base64ct::{Base64Unpadded, Encoding};

/// What is inside of a `data:` address. `None` when it is another kind of address or damaged.
pub(super) fn read(address: &str) -> Option<Vec<u8>> {
    let start = address.get(..5)?;
    if !start.eq_ignore_ascii_case("data:") {
        return None;
    }
    let (kind, data) = address[5..].split_once(',')?;
    if !kind.to_ascii_lowercase().ends_with(";base64") {
        return Some(without_percents(data));
    }
    let mut data = without_percents(data);
    data.retain(|byte| !byte.is_ascii_whitespace());
    let data = str::from_utf8(&data).ok()?.trim_end_matches('=');
    Base64Unpadded::decode_vec(data).ok()
}

/// The bytes of a text in which `%23` stands for `#`. A lone percent sign stays.
fn without_percents(text: &str) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let digit = |at: usize| char::from(*after.get(at)?).to_digit(16);
        match digit(0).zip(digit(1)).filter(|_| byte == b'%') {
            Some((first, second)) => {
                decoded.push((first * 16 + second) as u8);
                rest = &after[2..];
            }
            None => {
                decoded.push(byte);
                rest = after;
            }
        }
    }
    decoded
}
