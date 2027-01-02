use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use proc_macro2::{TokenStream, TokenTree};
use syn::{
    Attribute, File, ImplItemFn, ItemFn, ItemMod, LitStr, Macro, Pat,
    parse::Parser,
    visit::{self, Visit},
};

/// The macros whose text is for people who develop the app.
const INTERNAL_MACROS: [&str; 17] = [
    "tr",
    "debug",
    "info",
    "warn",
    "error",
    "trace",
    "log",
    "panic",
    "unreachable",
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "cfg",
    "actions",
    "env",
];
const INTERNAL_METHODS: [&str; 6] = [
    "expect",
    "debug_selector",
    "key_context",
    "starts_with",
    "ends_with",
    "strip_prefix",
];

/// Fails when a crate has a translation that nothing uses, or a text on the screen without one.
///
/// What looks like a text and stays the same in every language, such as the name of a product, goes
/// into the list `languages/same.json`.
pub fn check_translations(crate_folder: &str) {
    let folder = Path::new(crate_folder);
    let found = Found::in_folder(&folder.join("src"));
    let problems = match found {
        Ok(found) => found.problems(&folder.join("languages")),
        Err(error) => vec![format!("the code cannot be read: {error}")],
    };
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The texts in the code of a crate.
#[derive(Default)]
struct Found {
    translated: BTreeSet<String>,
    /// Texts outside of `tr!`, with their place.
    others: BTreeMap<String, String>,
    file: PathBuf,
}

impl Found {
    fn in_folder(folder: &Path) -> io::Result<Self> {
        let mut found = Self::default();
        let mut folders = vec![folder.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|extension| extension == "rs")
                    && !name.ends_with("tests")
                    && name != "test_support"
                {
                    let code = fs::read_to_string(&path)?;
                    found.file = path;
                    found.add(&code).map_err(io::Error::other)?;
                }
            }
        }
        Ok(found)
    }

    fn add(&mut self, code: &str) -> syn::Result<()> {
        self.visit_file(&syn::parse_str::<File>(code)?);
        Ok(())
    }

    fn problems(&self, languages: &Path) -> Vec<String> {
        let (translations, same) = match read_lists(languages) {
            Ok(lists) => lists,
            Err(problem) => return vec![problem],
        };
        let unused = translations
            .iter()
            .filter(|key| !self.translated.contains(*key));
        let unused = unused.map(|key| format!("nothing uses the translation of {key:?}"));
        let others = self.others.iter().filter(|(text, _)| !same.contains(*text));
        let others = others.map(|(text, place)| {
            format!("{place}: {text:?} needs `tr!`, or a place in languages/same.json")
        });
        let gone = same.iter().filter(|text| !self.others.contains_key(*text));
        let gone = gone.map(|text| format!("languages/same.json has {text:?}, which is gone"));
        unused.chain(others).chain(gone).collect()
    }

    fn literal(&mut self, literal: &LitStr) {
        let text = literal.value();
        if is_for_people(&text) {
            let line = literal.span().start().line;
            let place = format!("{}:{line}", self.file.display());
            self.others.entry(text).or_insert(place);
        }
    }

    /// Code inside of a macro, which the parser leaves as it is.
    fn tokens(&mut self, tokens: TokenStream) {
        let mut before = [String::new(), String::new()];
        for token in tokens {
            let now = match &token {
                TokenTree::Group(group) => {
                    let [name, mark] = &before;
                    match mark.as_str() {
                        "!" => self.call(&name.clone(), group.stream()),
                        "#" => {}
                        name if INTERNAL_METHODS.contains(&name) => {}
                        _ => self.tokens(group.stream()),
                    }
                    String::new()
                }
                TokenTree::Literal(literal) => {
                    if let Ok(mut text) = syn::parse_str::<LitStr>(&literal.to_string()) {
                        text.set_span(literal.span());
                        self.literal(&text);
                    }
                    String::new()
                }
                other => other.to_string(),
            };
            before = [std::mem::take(&mut before[1]), now];
        }
    }

    fn call(&mut self, name: &str, tokens: TokenStream) {
        if name == "tr" {
            self.translated.extend(keys(tokens.clone()));
            let values = tokens.into_iter().filter_map(|token| match token {
                TokenTree::Group(group) => Some(group.stream()),
                _ => None,
            });
            values.for_each(|value| self.tokens(value));
        } else if !INTERNAL_MACROS.contains(&name) {
            self.tokens(tokens);
        }
    }
}

/// What the macro `tr!` looks for.
fn keys(tokens: TokenStream) -> Vec<String> {
    let parse = |input: syn::parse::ParseStream| {
        let mut texts: Vec<(String, String)> = Vec::new();
        let mut label = String::new();
        while !input.is_empty() {
            if input.peek(LitStr) && (texts.is_empty() && label.is_empty() || !label.is_empty()) {
                let text = input.parse::<LitStr>()?.value();
                texts.push((std::mem::take(&mut label), text));
            } else if input.peek(syn::Ident)
                && input.peek2(syn::Token![:])
                && !input.peek2(syn::Token![::])
            {
                label = input.parse::<syn::Ident>()?.to_string();
                input.parse::<syn::Token![:]>()?;
            } else {
                input.parse::<TokenTree>()?;
            }
        }
        Ok(texts)
    };
    let texts = parse.parse2(tokens).unwrap_or_default();
    match texts.as_slice() {
        [(_, text), (label, context)] if label == "context" => vec![format!("{text} ({context})")],
        texts => texts.iter().map(|(_, text)| text.clone()).collect(),
    }
}

/// A word with a capital letter, or several words.
fn is_for_people(text: &str) -> bool {
    let mut plain = String::new();
    let mut is_value = false;
    for letter in text.chars() {
        match letter {
            '{' => is_value = true,
            '}' => is_value = false,
            _ if !is_value => plain.push(letter),
            _ => {}
        }
    }
    if plain.contains(['<', '>', '=', '\\', '_', '&']) || plain.contains("::") {
        return false;
    }
    let words: Vec<_> = plain.split_whitespace().collect();
    let is_word = |word: &&str| {
        let word = word.trim_matches(|letter: char| !letter.is_alphanumeric());
        word.len() > 1
            && word
                .chars()
                .all(|letter| letter.is_alphabetic() || letter == '’')
    };
    let is_title = |word: &str| {
        let mut letters = word.trim_start_matches(['“', '"', '(']).chars();
        letters.next().is_some_and(char::is_uppercase)
            && letters.next().is_some()
            && !letters.any(char::is_uppercase)
    };
    match words.as_slice() {
        [] => false,
        [word] => is_word(word) && is_title(word),
        words => words.iter().filter(|word| is_word(word)).count() > 1,
    }
}

type Lists = (BTreeSet<String>, BTreeSet<String>);

fn read_lists(languages: &Path) -> Result<Lists, String> {
    let file = languages.join("pt-BR.json");
    let text = fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    let translations: BTreeMap<String, String> =
        serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))?;
    let file = languages.join("same.json");
    let same = match fs::read_to_string(&file) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))?
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
        Err(error) => return Err(format!("{}: {error}", file.display())),
    };
    Ok((translations.into_keys().collect(), same))
}

fn is_test(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let syn::Meta::List(list) = &attribute.meta else {
            return attribute.path().is_ident("test");
        };
        attribute.path().is_ident("cfg") && list.tokens.to_string().contains("test")
    })
}

impl<'ast> Visit<'ast> for Found {
    /// The message of an error is the only attribute with a text for people.
    fn visit_attribute(&mut self, attribute: &'ast Attribute) {
        if let syn::Meta::List(list) = &attribute.meta
            && list.path.is_ident("error")
        {
            self.tokens(list.tokens.clone());
        }
    }

    fn visit_pat(&mut self, _: &'ast Pat) {}

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if !is_test(&item.attrs) {
            visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        if !is_test(&item.attrs) {
            visit::visit_item_fn(self, item);
        }
    }

    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        if !is_test(&item.attrs) {
            visit::visit_impl_item_fn(self, item);
        }
    }

    fn visit_macro(&mut self, call: &'ast Macro) {
        let name = call.path.segments.last();
        let name = name.map(|segment| segment.ident.to_string());
        self.call(&name.unwrap_or_default(), call.tokens.clone());
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if INTERNAL_METHODS.iter().any(|name| call.method == name) {
            self.visit_expr(&call.receiver);
        } else {
            visit::visit_expr_method_call(self, call);
        }
    }

    fn visit_lit_str(&mut self, literal: &'ast LitStr) {
        self.literal(literal);
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn finds_what_has_a_translation_and_what_needs_one() {
        let code = r#"
            enum Error {
                #[error("{}", tr!("{name} is too large", name = .0))]
                TooLarge(String),
                #[error("nobody reads {0} here")]
                Internal(String),
            }
            #[serde(rename = "Not This Either")]
            fn screen() {
                Button::new("add", tr!("Add View"));
                vec![tr!("Open", context: "state"), tr!(count, one: "{count} note", other: "{count} notes")];
                tr!("In {place}", place = find("a folder of the vault"));
                Label::new("Left Behind").debug_selector("Not This");
                log::warn!("the file cannot be read");
                format!("{name} is gone now");
                call("workspace-id", "NoteEditor");
                declare! {
                    /// Not for the Screen
                    NoteId
                }
            }
            #[cfg(test)]
            mod tests { fn one() { call("Only in Tests"); } }
        "#;
        let mut found = Found::default();
        found.add(code).expect("the code is valid");
        let translated: Vec<_> = found.translated.iter().map(String::as_str).collect();
        assert_eq!(
            translated,
            [
                "Add View",
                "In {place}",
                "Open (state)",
                "{count} note",
                "{count} notes",
                "{name} is too large"
            ]
        );
        let others: Vec<_> = found.others.keys().map(String::as_str).collect();
        assert_eq!(
            others,
            [
                "Left Behind",
                "a folder of the vault",
                "nobody reads {0} here",
                "{name} is gone now"
            ]
        );
    }
}
