const COMMON: &str = "a about after agora all am an and ao aos any anyone are as at be before by \
    can com como da das de depois did do does dos e ela ele em entre essa esse esta este every eu \
    fica ficam foi for from go goes had has have hoje how i if in is isso it its long many may me \
    meu minha mais much must my na não nas no nos now o of on or os ou our para pela pelo por \
    porque posso qual quais quando quantas quantos quanto que quem se sem ser should são só tenho \
    than that the their them there these they this to todo tem um uma use used uses vai was we \
    what when where which who why will with would você é às à";

/// The words a person or an agent would type in a search box, in the order of the question.
pub fn keywords(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    for word in text.split(|character: char| !character.is_alphanumeric()) {
        let word = word.to_lowercase();
        let is_common = COMMON.split_whitespace().any(|common| common == word);
        if word.chars().count() > 1 && !is_common && !words.contains(&word) {
            words.push(word);
        }
    }
    words
}
