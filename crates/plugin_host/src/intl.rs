//! What the prebuilt Hermes lacks for `Intl`. JavaScript formats, and ICU4X compares strings,
//! because its collation tables are many times smaller than the same data in JavaScript.

use std::cmp::Ordering;

use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{AlternateHandling, CaseLevel, CollatorOptions, Strength},
    preferences::{CollationCaseFirst, CollationNumericOrdering},
};
use icu_locale_core::Locale;
use rusty_hermes::{Error, Function, JsString, Object, Runtime, Value};
use serde::Deserialize;

use crate::{engine::Engine, session::text};

/// The resolved options of an `Intl.Collator`.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    sensitivity: Sensitivity,
    ignore_punctuation: bool,
    numeric: bool,
    case_first: CaseFirst,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Sensitivity {
    Base,
    Accent,
    Case,
    Variant,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CaseFirst {
    Upper,
    Lower,
    False,
}

/// The `IntlHost` that the guest uses when the engine has no `Intl`.
pub(crate) fn host_object<'rt>(
    runtime: &'rt Runtime,
    language: &str,
) -> rusty_hermes::Result<Object<'rt>> {
    let host = Object::new(runtime)?;
    host.set("language", JsString::new(runtime, language)?)?;
    host.set(
        "load",
        Function::from_closure(runtime, "load", 0, |runtime, _, _| {
            Engine::intl_installer(runtime)
        })?,
    )?;
    host.set(
        "createCollator",
        Function::from_closure(runtime, "createCollator", 2, |runtime, _, args| {
            let options = serde_json::from_str(&text(args, 1)?)
                .map_err(|error| Error::js_named("RangeError", error.to_string()))?;
            let collator = collator(&text(args, 0)?, options)?;
            Function::from_closure(runtime, "compare", 2, move |runtime, _, args| {
                let order = collator.compare(&text(args, 0)?, &text(args, 1)?);
                Ok(Value::from_number(runtime, sign(order)))
            })
            .map(Into::into)
        })?,
    )?;
    Ok(host)
}

fn sign(order: Ordering) -> f64 {
    f64::from(order as i8)
}

fn collator(locale: &str, options: Options) -> rusty_hermes::Result<CollatorBorrowed<'static>> {
    let locale = Locale::try_from_str(locale)
        .map_err(|error| Error::js_named("RangeError", error.to_string()))?;
    let mut preferences = CollatorPreferences::from(&locale);
    preferences.numeric_ordering = Some(if options.numeric {
        CollationNumericOrdering::True
    } else {
        CollationNumericOrdering::False
    });
    preferences.case_first = Some(match options.case_first {
        CaseFirst::Upper => CollationCaseFirst::Upper,
        CaseFirst::Lower => CollationCaseFirst::Lower,
        CaseFirst::False => CollationCaseFirst::False,
    });
    let mut settings = CollatorOptions::default();
    let (strength, case_level) = match options.sensitivity {
        Sensitivity::Base => (Strength::Primary, CaseLevel::Off),
        Sensitivity::Accent => (Strength::Secondary, CaseLevel::Off),
        Sensitivity::Case => (Strength::Primary, CaseLevel::On),
        Sensitivity::Variant => (Strength::Tertiary, CaseLevel::Off),
    };
    settings.strength = Some(strength);
    settings.case_level = Some(case_level);
    if options.ignore_punctuation {
        settings.alternate_handling = Some(AlternateHandling::Shifted);
    }
    Collator::try_new(preferences, settings).map_err(|error| Error::js(error.to_string()))
}
