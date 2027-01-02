use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Error, Expr, Ident, LitStr, Result, Token,
    parse::{Parse, ParseStream},
    parse_macro_input,
};

/// A text of the app in the language in use. The English stays in the code, and its translation is
/// in `languages/pt-BR.json` of the crate, under the English. Without one, the crate does not compile.
///
/// ```ignore
/// tr!("Add View")
/// tr!("Delete “{name}”?")
/// tr!("Moved to {folder}", folder = path.parent())
/// tr!("Open", context: "state of a task")
/// tr!(count, one: "{count} note", other: "{count} notes")
/// ```
///
/// A text without values is a `language::Text`, also in a `const`. The others are a `String`. Two
/// uses of the same English that need different translations have a context each, and the key
/// `Open (state of a task)`.
#[proc_macro]
pub fn tr(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let call = parse_macro_input!(input as Call);
    call.expand()
        .unwrap_or_else(|error| error.to_compile_error())
        .into()
}

enum Call {
    Text {
        text: LitStr,
        context: Option<LitStr>,
        values: Vec<(Ident, Expr)>,
    },
    Count {
        count: Box<Expr>,
        one: LitStr,
        other: LitStr,
        values: Vec<(Ident, Expr)>,
    },
}

impl Parse for Call {
    fn parse(input: ParseStream) -> Result<Self> {
        if !input.peek(LitStr) {
            let count = Box::new(input.parse()?);
            input.parse::<Token![,]>()?;
            let one = labeled(input, "one")?;
            input.parse::<Token![,]>()?;
            let other = labeled(input, "other")?;
            let values = values(input)?;
            return Ok(Self::Count {
                count,
                one,
                other,
                values,
            });
        }
        let text = input.parse()?;
        let has_context = input.peek(Token![,]) && input.peek2(Ident) && input.peek3(Token![:]);
        let context = if has_context {
            input.parse::<Token![,]>()?;
            Some(labeled(input, "context")?)
        } else {
            None
        };
        Ok(Self::Text {
            text,
            context,
            values: values(input)?,
        })
    }
}

fn labeled(input: ParseStream, label: &str) -> Result<LitStr> {
    let found: Ident = input.parse()?;
    if found != label {
        return Err(Error::new(found.span(), format!("expected `{label}:`")));
    }
    input.parse::<Token![:]>()?;
    input.parse()
}

fn values(input: ParseStream) -> Result<Vec<(Ident, Expr)>> {
    let mut values = Vec::new();
    while !input.is_empty() {
        input.parse::<Token![,]>()?;
        if input.is_empty() {
            break;
        }
        if !(input.peek(Ident) && input.peek2(Token![=])) {
            let help = "give each value a name, as in `tr!(\"In {folder}\", folder = path)`";
            return Err(input.error(help));
        }
        let name = input.parse()?;
        input.parse::<Token![=]>()?;
        values.push((name, input.parse()?));
    }
    Ok(values)
}

impl Call {
    fn expand(self) -> Result<TokenStream> {
        let text = match self {
            Self::Text {
                text,
                context,
                values,
            } => {
                let there = translation(&text, context.as_ref())?;
                if names(&text)?.is_empty() {
                    if let Some((name, _)) = values.first() {
                        return Err(Error::new(name.span(), "the text does not use this value"));
                    }
                    let (text, there) = (unescaped(&text), unescaped(&there));
                    quote!(::language::Text::new(&[#text, #there]))
                } else {
                    formatted(&text, &there, &values)
                }
            }
            Self::Count {
                count,
                one,
                other,
                values,
            } => {
                let one = formatted(&one, &translation(&one, None)?, &values);
                let other = formatted(&other, &translation(&other, None)?, &values);
                quote!(if #count == 1 { #one } else { #other })
            }
        };
        Ok(quote!({
            const _: () = crate::TRANSLATIONS_ARE_DECLARED;
            #text
        }))
    }
}

fn formatted(text: &LitStr, there: &LitStr, values: &[(Ident, Expr)]) -> TokenStream {
    let used = names(text).unwrap_or_default();
    let values = values
        .iter()
        .filter(|(name, _)| used.contains(&name.to_string()));
    let values: Vec<_> = values.map(|(name, value)| quote!(#name = #value)).collect();
    quote!(match ::language::current() {
        ::language::Language::English => ::std::format!(#text, #(#values),*),
        ::language::Language::Portuguese => ::std::format!(#there, #(#values),*),
    })
}

fn unescaped(text: &LitStr) -> LitStr {
    let plain = text.value().replace("{{", "{").replace("}}", "}");
    LitStr::new(&plain, text.span())
}

/// The values that a text has between braces.
fn names(text: &LitStr) -> Result<BTreeSet<String>> {
    let plain = text.value().replace("{{", "").replace("}}", "");
    let mut names = BTreeSet::new();
    for part in plain.split('{').skip(1) {
        let name = part.split(['}', ':']).next().unwrap_or_default();
        if name.is_empty() || name.starts_with(|first: char| first.is_ascii_digit()) {
            let help =
                "give each value a name, as in `{folder}`, so that a translation can move it";
            return Err(Error::new(text.span(), help));
        }
        names.insert(name.to_owned());
    }
    Ok(names)
}

fn translation(text: &LitStr, context: Option<&LitStr>) -> Result<LitStr> {
    let file = Path::new(&env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default())
        .join("languages/pt-BR.json");
    let key = match context {
        Some(context) => format!("{} ({})", text.value(), context.value()),
        None => text.value(),
    };
    let failed = |problem: String| Error::new(text.span(), problem);
    let translations = read(&file).map_err(&failed)?;
    let Some(there) = translations.get(&key) else {
        let file = file.display();
        return Err(failed(format!(
            "this text has no translation. Add a line for {key:?} to {file}"
        )));
    };
    let there = LitStr::new(there, text.span());
    if names(text)? != names(&there)? {
        let (file, there) = (file.display(), there.value());
        return Err(failed(format!(
            "the translation does not have the same values between braces: {there:?} in {file}"
        )));
    }
    Ok(there)
}

type Translations = Arc<BTreeMap<String, String>>;

/// Reads a file once for all texts of a crate. An editor keeps the macro running while the file
/// changes, so its time counts too.
fn read(file: &Path) -> std::result::Result<Translations, String> {
    static LAST: Mutex<Option<(PathBuf, SystemTime, Translations)>> = Mutex::new(None);
    let failed = |problem: &dyn std::fmt::Display| format!("{}: {problem}", file.display());
    let changed = fs::metadata(file)
        .and_then(|metadata| metadata.modified())
        .map_err(|error| failed(&error))?;
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((path, time, translations)) = &*last
        && path == file
        && *time == changed
    {
        return Ok(translations.clone());
    }
    let text = fs::read_to_string(file).map_err(|error| failed(&error))?;
    let translations: Translations = serde_json::from_str::<BTreeMap<_, _>>(&text)
        .map_err(|error| failed(&error))?
        .into();
    *last = Some((file.to_owned(), changed, translations.clone()));
    Ok(translations)
}
