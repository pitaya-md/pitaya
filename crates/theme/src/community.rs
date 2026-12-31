use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::{Arc, LazyLock};

use css::{
    ColorScheme, ColorSchemes, ComputedStyle, Declaration, Environment, Location, Longhand,
    Resolver, Stylesheet, Stylist, Value,
};

use crate::fonts::fonts_of;
use crate::hooks::{Hook, HookState, HookStyle, HookStyles, Properties, Tree};
use crate::icons::icons_of;
use crate::options::OptionStyles;
use crate::pictures::{picture_files, pictures_of};
use crate::tokens::{FOLLOWS, Reader};
use crate::{Diagnostic, Issue, Manifest, OptionChoices, Theme, ThemeOption};

const BASE: &str = "<base>";
const COMMUNITY_SHEET: usize = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub theme: Theme,
    /// Everything in the stylesheet that did not take effect, in source order.
    pub diagnostics: Vec<Diagnostic>,
}

/// Resolves the stylesheet of a community theme over the built-in theme of the same scheme.
/// `environment.color_scheme` says which of the two variants `source` is.
pub fn resolve(manifest: &Manifest, source: &str, environment: Environment) -> Resolved {
    resolve_with_options(manifest, &OptionChoices::new(), source, environment)
}

/// Like [`resolve`], with what the person chose for the options of the theme.
pub fn resolve_with_options(
    manifest: &Manifest,
    choices: &OptionChoices,
    source: &str,
    environment: Environment,
) -> Resolved {
    let scheme = environment.color_scheme;
    let name = manifest.theme_name(scheme);
    let theme_class = format!("theme-{name}");
    let path = manifest.stylesheet(scheme).as_str();
    let sheet = Arc::new(Stylesheet::parse(path, source));
    let options = OptionStyles::new(&manifest.options, choices, scheme);
    let has_accent = sheet
        .declarations()
        .any(|declaration| declaration.name() == "--accent")
        || options.variables.contains("--accent:");
    let mut sheets = vec![base_sheet(scheme, has_accent), sheet.clone()];
    if !options.variables.is_empty() {
        let source = format!("@layer base {{ body {{ {} }} }}", options.variables);
        sheets.push(Arc::new(Stylesheet::parse(BASE, &source)));
    }
    let stylist = Stylist::new(sheets);
    let tree = Tree {
        theme_class: &theme_class,
        option_classes: &options.classes,
        scheme,
    };

    let mut cascade = Cascade::new(&tree, &stylist, environment);
    let body = cascade.style(Hook::Body, HookState::Rest);
    let hooks: HookStyles = Hook::ALL
        .iter()
        .map(|hook| (*hook, cascade.hook_style(*hook)))
        .filter(|(_, style)| !style.is_empty())
        .collect();

    let base = Theme::builtin(scheme);
    let mut tokens = base.tokens.clone();
    let mut reader = Reader::new(&body, &environment);
    tokens.read(&mut reader);
    let (icons, icons_outside) = icons_of(&mut reader, manifest.stylesheet(scheme));
    if let Some(Value::ColorSchemes(schemes)) = body.get(Longhand::ColorScheme)
        && *schemes != ColorSchemes::default()
    {
        tokens.color_scheme = schemes.used(scheme);
    }

    let own_variables = body
        .variables()
        .map(|(name, _)| name)
        .filter(|name| {
            let location = body.variable_location(name);
            location.is_some_and(|location| *location.sheet != *BASE)
        })
        .map(Box::from)
        .collect();

    let mut diagnostics: Vec<Diagnostic> = sheet
        .diagnostics()
        .iter()
        .chain(cascade.resolver.diagnostics())
        .cloned()
        .map(Diagnostic::from)
        .collect();
    diagnostics.extend(reader.invalid.into_iter().map(|token| Diagnostic {
        location: token.location,
        issue: Issue::InvalidToken {
            variable: token.variable,
            value: token.value,
        },
    }));
    let option_classes: HashSet<_> = manifest
        .options
        .iter()
        .flat_map(ThemeOption::classes)
        .collect();
    diagnostics.extend(cascade.ineffective_selectors(&option_classes));
    diagnostics.extend(undrawn_properties(&sheet));
    diagnostics.extend(fonts_of(&sheet, manifest.stylesheet(scheme)).1);
    diagnostics.extend(picture_files(&sheet, manifest.stylesheet(scheme)).1);
    diagnostics.extend(icons_outside.into_iter().filter_map(|(variable, issue)| {
        let location = body.variable_location(&variable)?.clone();
        Some(Diagnostic { location, issue })
    }));
    diagnostics.extend(ineffective_variables(
        &sheet,
        &cascade.reached,
        &reader.known,
        &body,
    ));
    diagnostics.retain(|diagnostic| *diagnostic.location.sheet == *path);
    diagnostics.sort_by_key(|Diagnostic { location, .. }| (location.line, location.column));

    let label = match scheme {
        ColorScheme::Light => "Light",
        ColorScheme::Dark => "Dark",
    };
    Resolved {
        theme: Theme {
            name: name.into(),
            display_name: format!("{} {label}", manifest.display_name).into(),
            is_dark: scheme == ColorScheme::Dark,
            tokens,
            pictures: pictures_of(&hooks, manifest.stylesheet(scheme)),
            hooks,
            icons,
            own_variables: Arc::new(own_variables),
        },
        diagnostics,
    }
}

/// `has_accent` says that the community theme brings an accent, which the built-in theme does not
/// use for everything.
fn base_sheet(scheme: ColorScheme, has_accent: bool) -> Arc<Stylesheet> {
    static SHEETS: [LazyLock<Arc<Stylesheet>>; 4] = [
        LazyLock::new(|| parse_base(ColorScheme::Light, false)),
        LazyLock::new(|| parse_base(ColorScheme::Light, true)),
        LazyLock::new(|| parse_base(ColorScheme::Dark, false)),
        LazyLock::new(|| parse_base(ColorScheme::Dark, true)),
    ];
    let first = match scheme {
        ColorScheme::Light => 0,
        ColorScheme::Dark => 2,
    };
    SHEETS[first + usize::from(has_accent)].clone()
}

/// The variables of the built-in theme. Those that repeat or derive from another variable are
/// set on `body` with `var()`, so that they follow what a community theme sets.
fn parse_base(scheme: ColorScheme, has_accent: bool) -> Arc<Stylesheet> {
    let theme = Theme::builtin(scheme);
    let mut variables = String::new();
    for (name, value) in theme.css_variables() {
        let _ = writeln!(variables, "{name}: {value};");
    }
    let mut derived = String::new();
    for (alias, target) in FOLLOWS {
        let _ = writeln!(derived, "{alias}: var({target});");
    }
    let primitive = &theme.tokens.primitive;
    let scales = [
        ("slate", "ink", &primitive.ink),
        ("rose", "amber", &primitive.amber),
        ("rose-d", "amber-d", &primitive.amber_dark),
    ];
    for (alias, target, scale) in scales {
        for (step, _) in scale.iter() {
            let _ = writeln!(derived, "--{alias}-{step}: var(--{target}-{step});");
        }
    }
    if has_accent {
        derived.push_str(include_str!("community/accent.css"));
    }
    let rules = include_str!("community/base.css");
    let source = format!("@layer base {{ :root {{ {variables} }} body {{ {derived} }} }}\n{rules}");
    Arc::new(Stylesheet::parse(BASE, &source))
}

/// How far a declaration of the community sheet got.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Hook,
    Theme,
}

type Position = (u32, u32);

fn position(location: &Location) -> Position {
    (location.line, location.column)
}

struct Cascade<'a> {
    tree: &'a Tree<'a>,
    resolver: Resolver<'a>,
    styles: HashMap<(Hook, HookState), Arc<ComputedStyle>>,
    community: &'a Stylesheet,
    /// What each selector of the community sheet styles, with whether the app itself draws any
    /// of it on every system.
    matched_selectors: HashMap<Position, bool>,
    reached: HashMap<Position, Reach>,
}

impl<'a> Cascade<'a> {
    fn new(tree: &'a Tree<'a>, stylist: &'a Stylist, environment: Environment) -> Self {
        Self {
            tree,
            resolver: Resolver::new(stylist, environment),
            styles: HashMap::new(),
            community: &stylist.sheets()[COMMUNITY_SHEET],
            matched_selectors: HashMap::new(),
            reached: HashMap::new(),
        }
    }

    fn style(&mut self, hook: Hook, state: HookState) -> Arc<ComputedStyle> {
        if let Some(style) = self.styles.get(&(hook, state)) {
            return style.clone();
        }
        let parent = hook
            .parent()
            .map(|parent| self.style(parent, state.of_ancestors()));

        let is_theme = matches!(hook, Hook::Root | Hook::Body) && state == HookState::Rest;
        let reach = if is_theme { Reach::Theme } else { Reach::Hook };
        let matches = self.resolver.matches(&self.tree.element(hook, state));
        for matched in &matches {
            if !std::ptr::eq(matched.sheet(), self.community) {
                continue;
            }
            let known = self.matched_selectors.entry(position(&matched.location()));
            let is_new = matches!(known, Entry::Vacant(_));
            *known.or_default() |= !hook.is_system_surface();
            if is_new || is_theme {
                self.mark(matched.declarations(), reach);
            }
        }
        let style = Arc::new(self.resolver.cascade(&matches, parent.as_deref()));
        self.styles.insert((hook, state), style.clone());
        style
    }

    fn mark(&mut self, declarations: &[Declaration], reach: Reach) {
        for declaration in declarations {
            let position = position(&self.community.location_of(declaration));
            let reached = self.reached.entry(position).or_insert(reach);
            if reach == Reach::Theme {
                *reached = reach;
            }
        }
    }

    fn hook_style(&mut self, hook: Hook) -> HookStyle {
        let rest = properties(hook, &self.style(hook, HookState::Rest));
        let mut state = |state| {
            let properties = properties(hook, &self.style(hook, state));
            (properties != rest).then_some(properties)
        };
        let hover = state(HookState::Hover);
        let focus = state(HookState::Focus);
        let active = state(HookState::Active);
        HookStyle {
            rest,
            hover,
            focus,
            active,
        }
    }

    /// Selectors that need an option of the theme can have no effect now and have one later.
    fn ineffective_selectors(&self, option_classes: &HashSet<String>) -> Vec<Diagnostic> {
        self.resolver
            .active_selectors()
            .filter(|selector| std::ptr::eq(selector.sheet(), self.community))
            .filter_map(|selector| {
                let location = selector.location();
                let pseudo_element = selector.pseudo_element();
                let selector = selector.selector();
                if let Some(pseudo_element) = pseudo_element {
                    let issue = Issue::Css(css::Issue::UnsupportedSelector {
                        selector: selector.into(),
                        feature: format!("::{}", pseudo_element.name()).into(),
                    });
                    return Some(Diagnostic { location, issue });
                }
                let issue = match self.matched_selectors.get(&position(&location)) {
                    None if names_class(selector, option_classes) => return None,
                    None => Issue::UnknownHook(selector.into()),
                    Some(false) => Issue::SystemSurface(selector.into()),
                    Some(true) => return None,
                };
                Some(Diagnostic { location, issue })
            })
            .collect()
    }
}

fn names_class(selector: &str, classes: &HashSet<String>) -> bool {
    selector.split('.').skip(1).any(|rest| {
        let is_name = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_');
        let end = rest.find(|letter| !is_name(letter)).unwrap_or(rest.len());
        classes.contains(&rest[..end])
    })
}

/// `currentcolor` becomes the color itself, since only this cascade knows what a hook inherits.
/// Each kind of callout has a color of its own, which only the note knows.
fn properties(hook: Hook, style: &ComputedStyle) -> Properties {
    let is_known = hook != Hook::Callout
        || style
            .declared_by(COMMUNITY_SHEET)
            .any(|(longhand, _)| longhand == Longhand::Color);
    style
        .declared_by(COMMUNITY_SHEET)
        .map(|(longhand, value)| match value {
            Value::CurrentColor if is_known => (longhand, Value::Color(style.color())),
            value => (longhand, value.clone()),
        })
        .collect()
}

/// Properties that only plugins can use, because the interface itself is not laid out by CSS.
fn undrawn_properties(sheet: &Stylesheet) -> impl Iterator<Item = Diagnostic> {
    let is_drawn = |longhand| {
        !matches!(
            longhand,
            Longhand::Appearance
                | Longhand::AspectRatio
                | Longhand::BorderCollapse
                | Longhand::BorderSpacing
                | Longhand::BoxOrient
                | Longhand::CaptionSide
                | Longhand::Content
                | Longhand::Fill
                | Longhand::FillOpacity
                | Longhand::FontVariantNumeric
                | Longhand::GridAutoColumns
                | Longhand::GridAutoFlow
                | Longhand::GridAutoRows
                | Longhand::GridColumnEnd
                | Longhand::GridColumnStart
                | Longhand::GridRowEnd
                | Longhand::GridRowStart
                | Longhand::GridTemplateAreas
                | Longhand::GridTemplateColumns
                | Longhand::GridTemplateRows
                | Longhand::LineClamp
                | Longhand::Stroke
                | Longhand::StrokeOpacity
                | Longhand::StrokeWidth
                | Longhand::TableLayout
                | Longhand::Transform
                | Longhand::VerticalAlign
        )
    };
    sheet
        .declarations()
        .filter(move |declaration| {
            let longhand = Longhand::from_name(declaration.name());
            longhand.is_some_and(|longhand| !is_drawn(longhand))
        })
        .map(|declaration| Diagnostic {
            location: sheet.location_of(declaration),
            issue: Issue::Css(css::Issue::UnsupportedProperty(declaration.name().into())),
        })
}

/// Variables that reached some hook but changed nothing in the theme.
fn ineffective_variables(
    sheet: &Stylesheet,
    reached: &HashMap<Position, Reach>,
    tokens: &HashSet<Box<str>>,
    body: &ComputedStyle,
) -> Vec<Diagnostic> {
    let declarations: Vec<_> = sheet
        .declarations()
        .map(|declaration| (sheet.location_of(declaration), declaration))
        .filter_map(|(location, declaration)| {
            let reach = *reached.get(&position(&location))?;
            Some((location, declaration, reach))
        })
        .collect();

    let mut definitions: HashMap<&str, Vec<&Declaration>> = HashMap::new();
    let mut pending = Vec::new();
    for (_, declaration, _) in &declarations {
        let name = declaration.name();
        if declaration.is_custom_property() {
            definitions.entry(name).or_default().push(declaration);
        }
        if !declaration.is_custom_property() || tokens.contains(name) {
            pending.extend(declaration.references());
        }
    }
    let mut used = HashSet::new();
    while let Some(name) = pending.pop() {
        if used.insert(name) {
            let definitions = definitions.get(name).into_iter().flatten();
            pending.extend(definitions.flat_map(|definition| definition.references()));
        }
    }

    declarations
        .iter()
        .filter(|(_, declaration, _)| declaration.is_custom_property())
        .filter_map(|(location, declaration, reach)| {
            let name = declaration.name();
            let is_shadowed = || {
                body.variable_location(name)
                    .is_some_and(|winner| *winner.sheet == *BASE)
            };
            let issue = match reach {
                _ if !tokens.contains(name) => {
                    (!used.contains(name)).then(|| Issue::UnusedVariable(name.into()))
                }
                Reach::Hook => Some(Issue::LocalToken(name.into())),
                Reach::Theme => is_shadowed().then(|| Issue::ShadowedToken(name.into())),
            };
            Some(Diagnostic {
                location: location.clone(),
                issue: issue?,
            })
        })
        .collect()
}
