use std::sync::Arc;

use css::{
    Color, ColorScheme, ComputedStyle, Environment, FontFamilies, FontFamily, FromCss, Gradient,
    Longhand, Match, RelativeLength, Resolver, Stylesheet, Stylist, Value,
};
use theme::Theme;

use super::icons::{IconSearch, can_set_icon};
use super::page::{Element, Part};
use super::pictures::{PLACES, PagePicture, PictureFiles, PictureSearch};
use super::rules::{Declaration, Rule};

const DEFAULTS: &str = include_str!("defaults.css");
/// The font of notes, which sizes in `em` of the page are relative to.
pub(super) const TEXT_SIZE: f32 = 16.;

/// What WCAG 2 asks for text, and for large text and parts of the interface.
const LEAST_TEXT_CONTRAST: f32 = 4.5;
pub(super) const LEAST_CONTRAST: f32 = 3.;
/// Above [`LEAST_CONTRAST`], because what is written to the stylesheet is rounded.
const LEAST_LINK_CONTRAST: f32 = 3.1;
/// Below this, text is not meant to be read.
pub(super) const LEAST_VISIBLE_CONTRAST: f32 = 1.5;

type Variables = Vec<Declaration>;

/// The stylesheets of a page of Obsidian in one color scheme.
pub(super) struct Sheets {
    scheme: ColorScheme,
    before: [Arc<Stylesheet>; 2],
    theme: Arc<Stylesheet>,
    stylist: Stylist,
    icons: Arc<IconSearch>,
    pictures: Arc<PictureSearch>,
    files: Arc<PictureFiles>,
}

impl Sheets {
    pub(super) fn new(source: &str, scheme: ColorScheme, files: Arc<PictureFiles>) -> Self {
        let sheet = |name, source: &str| Arc::new(Stylesheet::parse(name, source));
        let before = [
            sheet("pitaya", &own_values(scheme)),
            sheet("defaults", DEFAULTS),
        ];
        let theme = sheet("theme", source);
        let stylist = Self::stylist(&before, &theme, None);
        let resolver = Resolver::new(&stylist, environment(scheme));
        let icons = Arc::new(IconSearch::new(&resolver));
        let pictures = Arc::new(PictureSearch::new(&resolver));
        Self {
            scheme,
            before,
            theme,
            stylist,
            icons,
            pictures,
            files,
        }
    }

    fn stylist(
        before: &[Arc<Stylesheet>; 2],
        theme: &Arc<Stylesheet>,
        added: Option<Stylesheet>,
    ) -> Stylist {
        let sheets = before.iter().chain([theme]).cloned();
        Stylist::new(sheets.chain(added.map(Arc::new)).collect())
    }

    /// The page with these classes on `body`.
    pub(super) fn page(&self, classes: &[String]) -> Page {
        Page::new(self, classes)
    }

    /// The rules that the page with these classes on `body` has, by their keys. Pages with the same
    /// rules look the same.
    pub(super) fn rules_of(&self, classes: &[String]) -> Vec<u64> {
        let mut resolver = self.resolver();
        let mut rules = Vec::new();
        for (part, is_hovered) in Part::all().flat_map(|part| [(part, false), (part, true)]) {
            if is_hovered && part.is_only_for_icons() {
                continue;
            }
            let element = Element {
                part,
                scheme: self.scheme,
                classes,
                is_hovered,
                callout: None,
            };
            rules.extend(resolver.matches(&element).iter().map(Match::rule_key));
            rules.push(u64::MAX);
        }
        let page = Element {
            part: Part::ROOT,
            scheme: self.scheme,
            classes,
            is_hovered: false,
            callout: None,
        };
        rules.extend(self.icons.rules_of(&mut resolver, page));
        rules.extend(self.pictures.rules_of(&mut resolver, page));
        rules
    }

    pub(super) fn scheme(&self) -> ColorScheme {
        self.scheme
    }

    fn resolver(&self) -> Resolver<'_> {
        Resolver::new(&self.stylist, environment(self.scheme))
    }

    /// The same with one more stylesheet after the one of the theme.
    pub(super) fn with(&self, added: &str) -> Self {
        let added = Stylesheet::parse("added", added);
        Self {
            scheme: self.scheme,
            before: self.before.clone(),
            theme: self.theme.clone(),
            stylist: Self::stylist(&self.before, &self.theme, Some(added)),
            icons: self.icons.clone(),
            pictures: self.pictures.clone(),
            files: self.files.clone(),
        }
    }
}

pub(super) fn environment(scheme: ColorScheme) -> Environment {
    Environment {
        viewport_width: 1280.,
        viewport_height: 800.,
        color_scheme: scheme,
        font_size: TEXT_SIZE,
    }
}

/// How a theme of Obsidian looks in one color scheme, and what that is in Pitaya.
pub(super) struct Converter {
    default_page: Page,
    link: FollowsAccent,
    pub look: Look,
}

/// Which colors of links are the accent, whatever it is.
#[derive(Clone, Copy)]
struct FollowsAccent {
    rest: bool,
    hover: bool,
}

/// What Pitaya gets from a page. It holds every variable, also those that are as in Pitaya.
#[derive(PartialEq, Eq)]
pub(super) struct Look {
    variables: Rule,
    rules: Vec<Rule>,
}

impl Look {
    pub(super) fn all(&self) -> impl Iterator<Item = &Rule> {
        [&self.variables].into_iter().chain(&self.rules)
    }

    pub(super) fn rule(&self, selector: &str) -> &[Declaration] {
        let rule = self.all().find(|rule| rule.selector == selector);
        rule.map_or(&[], |rule| &rule.declarations)
    }
}

impl Converter {
    /// `classes` are on `body` before the person changes an option.
    pub(super) fn new(sheets: &Sheets, classes: &[String]) -> Self {
        let default_page = Sheets::new("", sheets.scheme, Arc::default()).page(&[]);
        let page = sheets.page(classes);
        let link = page.links_that_follow(&sheets.with(OTHER_ACCENT).page(classes));
        let look = page.look(&default_page, link);
        Self {
            default_page,
            link,
            look,
        }
    }

    pub(super) fn look_of(&self, page: &Page) -> Look {
        page.look(&self.default_page, self.link)
    }

    /// The rules that give Pitaya the look that the theme gives Obsidian. None when the theme says
    /// nothing about the color scheme.
    pub(super) fn rules(&self) -> Vec<Rule> {
        let defaults = self.default_page.variables();
        let mut rules: Vec<_> = self.look.all().cloned().collect();
        let variables = &mut rules[0].declarations;
        variables.retain(|variable| !defaults.contains(variable));
        let only_links = variables
            .iter()
            .all(|(name, _)| LINK_VARIABLES.contains(&&**name))
            && self
                .look
                .rules
                .iter()
                .all(|rule| rule.selector == LINK_HOVER);
        if only_links { Vec::new() } else { rules }
    }
}

/// A rule as text.
pub(super) fn block<'a>(
    selector: &str,
    declarations: impl IntoIterator<Item = &'a Declaration>,
) -> String {
    let declarations = declarations.into_iter();
    let declarations: String = declarations
        .map(|(name, value)| format!("\t{name}: {value};\n"))
        .collect();
    format!("{selector} {{\n{declarations}}}\n")
}

const LINK_VARIABLES: [&str; 3] = ["--link", "--link-broken", "--markdown-link-mark-color"];
const LINK_HOVER: &str = ".markdown-surface a:hover";

/// How Obsidian applies an accent that the person chose, which shows what follows it.
const OTHER_ACCENT: &str =
    ":root:root:root body { --accent-h: 300; --accent-s: 100%; --accent-l: 40% }";

/// The page of Obsidian with a theme.
pub(super) struct Page {
    scheme: ColorScheme,
    environment: Environment,
    styles: Vec<ComputedStyle>,
    /// The styles while the pointer is on a part.
    hovered: Vec<ComputedStyle>,
    icons: Variables,
    pictures: [Option<PagePicture>; PLACES.len()],
}

impl Page {
    fn new(sheets: &Sheets, classes: &[String]) -> Self {
        let (mut resolver, scheme) = (sheets.resolver(), sheets.scheme);
        let mut resolve = |is_hovered| {
            let mut styles: Vec<ComputedStyle> = Vec::with_capacity(Part::COUNT);
            for part in Part::all() {
                let parent = part.parent().map(|parent| &styles[parent.index()]);
                let element = Element {
                    part,
                    scheme,
                    classes,
                    is_hovered,
                    callout: None,
                };
                let mut matches = Vec::new();
                if !part.is_only_for_icons() {
                    matches = resolver.matches(&element);
                } else if !is_hovered {
                    matches = resolver.matches(&element);
                    matches.retain(can_set_icon);
                }
                let style = resolver.cascade(&matches, parent);
                styles.push(style);
            }
            styles
        };
        let (styles, hovered) = (resolve(false), resolve(true));
        let page = Element {
            part: Part::ROOT,
            scheme,
            classes,
            is_hovered: false,
            callout: None,
        };
        Self {
            scheme,
            environment: environment(scheme),
            icons: sheets.icons.on_page(&mut resolver, page, &styles),
            pictures: sheets
                .pictures
                .on_page(&sheets.files, &mut resolver, page, &styles),
            styles,
            hovered,
        }
    }

    fn look(&self, defaults: &Self, link: FollowsAccent) -> Look {
        let mut variables = self.variables();
        variables.extend(self.links(link.rest));
        let mut rules = self.rules(defaults);
        rules.extend(self.link_hover(link.hover));
        Look {
            variables: Rule {
                selector: "body",
                declarations: variables,
            },
            rules,
        }
    }

    /// The page as it is around and in any part that the pointer is on.
    pub(super) fn hovered(&self) -> Self {
        Self {
            scheme: self.scheme,
            environment: self.environment,
            styles: self.hovered.clone(),
            hovered: self.hovered.clone(),
            icons: self.icons.clone(),
            pictures: self.pictures.clone(),
        }
    }

    pub(super) fn pictures(&self) -> &[Option<PagePicture>; PLACES.len()] {
        &self.pictures
    }

    pub(super) fn style(&self, part: Part) -> &ComputedStyle {
        &self.styles[part.index()]
    }

    pub(super) fn color(&self, part: Part) -> Color {
        self.style(part).color()
    }

    /// The color behind the text of a part.
    pub(super) fn background(&self, part: Part) -> Color {
        let layers = part.with_ancestors().map(|part| self.own_background(part));
        self.flatten(layers.collect())
    }

    /// The background of a part around the note.
    pub(super) fn surface(&self, part: Part) -> Color {
        self.behind_text(self.background(part), self.background(Part::PREVIEW))
    }

    /// Pitaya has one text color for everything, so a background that hides it gives way.
    fn behind_text(&self, color: Color, instead: Color) -> Color {
        match color.contrast(self.text()) < LEAST_CONTRAST {
            true => instead,
            false => color,
        }
    }

    /// The color of the text in a part. Some themes make it transparent and draw a gradient there.
    fn ink(&self, part: Part) -> Color {
        let background = self.background(part);
        let color = self.flatten(vec![self.color(part), background]);
        match color.contrast(background) < LEAST_VISIBLE_CONTRAST {
            true => self.text(),
            false => color,
        }
    }

    pub(super) fn text(&self) -> Color {
        let color = self.color(Part::TEXT);
        color.readable_on(self.background(Part::PREVIEW), LEAST_TEXT_CONTRAST)
    }

    /// Themes also write one color as a gradient.
    fn fill_gradient(&self, part: Part) -> Option<Gradient> {
        Gradient::of_background(|property| self.style(part).get(property))
    }

    pub(super) fn own_gradient(&self, part: Part) -> Option<Gradient> {
        let gradient = self.fill_gradient(part)?;
        (gradient.from.color != gradient.to.color).then_some(gradient)
    }

    /// The gradient that shows in a part, which can belong to something around it up to `last`.
    pub(super) fn gradient(&self, part: Part, last: Part) -> Option<Gradient> {
        for around in part.with_ancestors() {
            if let Some(gradient) = self.own_gradient(around) {
                return Some(gradient);
            }
            if self.own_background(around).alpha > 0. || around == last {
                break;
            }
        }
        None
    }

    /// A gradient counts as the color in its middle.
    pub(super) fn own_background(&self, part: Part) -> Color {
        if let Some(gradient) = self.fill_gradient(part) {
            return gradient.color_at(0.5);
        }
        match self.style(part).get(Longhand::BackgroundColor) {
            Some(Value::Color(color)) => *color,
            Some(Value::CurrentColor) => self.color(part),
            _ => Color::TRANSPARENT,
        }
    }

    /// Lays colors over each other, the uppermost first, down to the window itself.
    pub(super) fn flatten(&self, layers: Vec<Color>) -> Color {
        let window = match self.scheme {
            ColorScheme::Light => Color::rgb(0xffffff),
            ColorScheme::Dark => Color::BLACK,
        };
        layers.into_iter().rev().fold(window, |below, layer| {
            let opaque = Color { alpha: 1., ..layer };
            opaque.mix(below, layer.alpha.clamp(0., 1.) * 100.)
        })
    }

    pub(super) fn variable<T: FromCss>(&self, name: &str) -> Option<T> {
        T::from_css(self.style(Part::BODY).variable(name)?, &self.environment)
    }

    fn variables(&self) -> Variables {
        let mut variables = Variables::new();
        self.surfaces(&mut variables);
        self.texts(&mut variables);
        self.accents(&mut variables);
        self.code(&mut variables);
        self.headings(&mut variables);
        self.fonts(&mut variables);
        self.callouts(&mut variables);
        self.graph(&mut variables);
        variables.extend(self.icons.iter().cloned());
        variables
    }

    fn surfaces(&self, variables: &mut Variables) {
        let note = self.background(Part::PREVIEW);
        let sidebar = self.surface(Part::FILE_LIST);
        let bar = self.surface(Part::TAB_BAR);
        let menu = self.surface(Part::MENU);
        let status_bar = self.surface(Part::STATUS_BAR);
        let over = |name: &str, below: Color, fallback: Color| {
            let color = self.variable(name);
            color.map_or(fallback, |color| self.flatten(vec![color, below]))
        };
        let secondary = over("--background-secondary", note, sidebar);
        let secondary = self.behind_text(secondary, note);
        let border = over("--background-modifier-border", note, note);
        let strong = over("--background-modifier-border-hover", note, border);
        let quiet = self.text().mix(note, 8.);
        let hover = over("--background-modifier-hover", note, border);
        let hover = self.behind_text(hover, quiet);
        let active = over("--background-modifier-active-hover", note, hover);
        let menu_hover = over("--background-modifier-hover", menu, border);
        let field = over("--background-modifier-form-field", note, note);
        let field = self.behind_text(field, note);
        variables.extend(
            [
                ("--bg-primary", note),
                ("--bg-secondary", secondary),
                ("--bg-tertiary", hover),
                ("--bg-elevated", menu),
                ("--bg-hover", hover),
                ("--bg-active", self.behind_text(active, quiet)),
                ("--border", border),
                ("--border-subtle", border.mix(note, 60.)),
                ("--border-strong", strong),
                ("--input-bg", field),
                ("--input-border", border),
                ("--menu-bg", menu),
                ("--menu-border", over("--menu-border-color", menu, border)),
                ("--menu-hover", self.behind_text(menu_hover, quiet)),
                ("--modal-bg", self.surface(Part::MODAL)),
                ("--modal-border", over("--modal-border-color", note, border)),
                ("--sidebar-bg", sidebar),
                ("--sidebar-border", over("--divider-color", sidebar, border)),
                (
                    "--sidebar-tree-guide",
                    over("--nav-indentation-guide-color", sidebar, border),
                ),
                ("--tab-bg", bar),
                ("--tab-active-bg", self.surface(Part::ACTIVE_TAB)),
                ("--statusbar-bg", status_bar),
                (
                    "--statusbar-border",
                    over("--status-bar-border-color", status_bar, border),
                ),
                (
                    "--scrollbar-thumb",
                    over("--scrollbar-thumb-bg", note, border),
                ),
                (
                    "--scrollbar-hover",
                    over("--scrollbar-active-thumb-bg", note, strong),
                ),
            ]
            .map(|(name, color)| (name.into(), color.to_string())),
        );
        self.scrollbar(variables);
    }

    /// What a theme leaves out stays as in the built-in one.
    fn scrollbar(&self, variables: &mut Variables) {
        let track = self.variable::<Color>("--scrollbar-bg");
        let width = self.variable::<RelativeLength>("--scrollbar-width");
        let radius = self.variable::<RelativeLength>("--scrollbar-radius");
        variables.extend(track.map(|track| ("--scrollbar-track".into(), track.to_string())));
        variables.extend(width.map(|width| ("--scrollbar-width".into(), width.to_string())));
        variables.extend(radius.map(|radius| ("--scrollbar-radius".into(), radius.to_string())));
    }

    fn texts(&self, variables: &mut Variables) {
        let note = self.background(Part::PREVIEW);
        let normal = self.text();
        let muted = self.variable("--text-muted").unwrap_or(normal);
        let muted = muted.readable_on(note, LEAST_CONTRAST);
        let muted = muted.readable_on(self.surface(Part::FILE_LIST), LEAST_CONTRAST);
        let faint = self.variable("--text-faint").unwrap_or(muted);
        let field = self.variable("--background-modifier-form-field");
        let field = field.map_or(note, |field| self.flatten(vec![field, note]));
        let hint = faint.readable_on(self.behind_text(field, note), LEAST_CONTRAST);
        let mut set =
            |name: &'static str, color: Color| variables.push((name.into(), color.to_string()));
        set("--text-primary", normal);
        set("--text-secondary", normal.mix(muted, 50.));
        set("--text-muted", muted);
        set("--text-disabled", faint);
        set("--text-placeholder", hint);
        for (name, theirs) in [
            ("--link-hover", "--link-color-hover"),
            ("--editor-selection-bg", "--text-selection"),
            ("--status-error", "--text-error"),
            ("--status-error-foreground", "--text-error"),
            ("--status-warning", "--text-warning"),
            ("--status-warning-foreground", "--text-warning"),
            ("--status-success", "--text-success"),
            ("--status-success-foreground", "--text-success"),
        ] {
            if let Some(color) = self.variable(theirs) {
                set(name, color);
            }
        }
        for (name, theirs) in [
            ("--error-bg", "--text-error"),
            ("--warning-bg", "--text-warning"),
            ("--success-bg", "--text-success"),
        ] {
            if let Some(color) = self.variable::<Color>(theirs) {
                set(name, color.mix(note, 14.));
            }
        }
        let tag = self.background(Part::TAG);
        set("--tag-text", self.ink(Part::TAG));
        set("--tag-bg", tag);
        set("--bg-tag", tag);
        let highlight = self.own_background(Part::MARK);
        if highlight.alpha > 0. {
            set("--markdown-highlight-color", highlight);
        }
    }

    /// Compares the links with those of the same page with another accent.
    fn links_that_follow(&self, with_other_accent: &Self) -> FollowsAccent {
        let link = self.color(Part::LINK);
        let (hovered, other) = (self.hovered(), with_other_accent.hovered());
        FollowsAccent {
            rest: link == self.readable_link(Part::LINK)
                && self.variable("--text-accent") == Some(link)
                && link != with_other_accent.color(Part::LINK),
            hover: hovered.color(Part::LINK) != other.color(Part::LINK),
        }
    }

    fn readable_link(&self, part: Part) -> Color {
        let note = self.background(Part::PREVIEW);
        self.ink(part).readable_on(note, LEAST_LINK_CONTRAST)
    }

    /// The colors of links, and of those to notes that do not exist. A link with the accent stays
    /// with it when the person chooses another one.
    fn links(&self, follows_accent: bool) -> Variables {
        let note = self.background(Part::PREVIEW);
        let link = self.readable_link(Part::LINK);
        let unresolved = self.readable_link(Part::UNRESOLVED_LINK);
        let is_accent = follows_accent && self.variable("--text-accent") == Some(link);
        let link_value = match is_accent {
            true => "var(--accent-text)".to_owned(),
            false => link.to_string(),
        };

        let opacity = self.opacity(Part::UNRESOLVED_LINK);
        let is_readable =
            |share: &f32| unresolved.mix(note, *share).contrast(note) >= LEAST_LINK_CONTRAST;
        let mut shares = (0..=20u8).map(|step| f32::from(step) * 5.);
        let share = shares.find(|share| *share >= opacity * 100. && is_readable(share));
        let share = share.unwrap_or(100.);
        let broken_value = match unresolved == link {
            true => format!("color-mix(in srgb, var(--link) {share}%, var(--bg-primary))"),
            false => unresolved.mix(note, share).to_string(),
        };
        let underline = "color-mix(in srgb, var(--link) 34%, transparent)".to_owned();
        vec![
            ("--link".into(), link_value),
            ("--link-broken".into(), broken_value),
            ("--markdown-link-mark-color".into(), underline),
        ]
    }

    /// The color of a link under the pointer, unless it is the one that links always have.
    fn link_hover(&self, follows_accent: bool) -> Option<Rule> {
        let hovered = self.hovered();
        let color = hovered.color(Part::LINK);
        let note = hovered.background(Part::PREVIEW);
        if color == self.color(Part::LINK) || color.contrast(note) < LEAST_LINK_CONTRAST {
            return None;
        }
        let value = match follows_accent {
            true => "var(--accent-hover)".to_owned(),
            false => color.to_string(),
        };
        Some(Rule {
            selector: LINK_HOVER,
            declarations: vec![("color".into(), value)],
        })
    }

    fn accents(&self, variables: &mut Variables) {
        let Some(accent) = self.variable::<Color>("--interactive-accent") else {
            return;
        };
        let hover = self
            .variable("--interactive-accent-hover")
            .unwrap_or(accent);
        let note = self.background(Part::PREVIEW);
        let accent = self.flatten(vec![accent, note]);
        let share = match self.scheme {
            ColorScheme::Light => 12.,
            ColorScheme::Dark => 16.,
        };
        let subtle = accent.mix(note, share);
        let on_accent = self.variable("--text-on-accent");
        let on_accent = on_accent
            .filter(|color: &Color| color.contrast(accent) >= LEAST_CONTRAST)
            .unwrap_or_else(|| accent.readable_ink());
        let text = self.variable("--text-accent").unwrap_or(accent);
        variables.extend(
            [
                ("--accent", accent),
                ("--accent-hover", hover),
                ("--accent-active", hover),
                ("--accent-border", accent),
                ("--accent-subtle", subtle),
                ("--accent-text", text),
                ("--bg-selected", subtle),
                ("--border-focus", accent),
                ("--tab-accent", accent),
                ("--text-on-accent", on_accent),
                ("--btn-primary-bg", accent),
                ("--btn-primary-hover", hover),
                ("--btn-primary-text", on_accent),
                ("--tag-active-bg", subtle),
                ("--tag-active-text", text),
                (
                    "--input-focus-ring",
                    Color {
                        alpha: 0.2,
                        ..accent
                    },
                ),
            ]
            .map(|(name, color)| (name.into(), color.to_string())),
        );
    }

    fn code(&self, variables: &mut Variables) {
        let mut set =
            |name: &'static str, color: Color| variables.push((name.into(), color.to_string()));
        set("--bg-code", self.background(Part::CODE_BLOCK));
        set("--markdown-inline-code-color", self.ink(Part::INLINE_CODE));
        set("--syntax-heading", self.ink(Part::H2));
        for (name, theirs) in [
            ("--syntax-keyword", "--code-keyword"),
            ("--syntax-string", "--code-string"),
            ("--syntax-comment", "--code-comment"),
            ("--syntax-number", "--code-value"),
            ("--syntax-function", "--code-function"),
            ("--syntax-type", "--code-function"),
            ("--syntax-operator", "--code-operator"),
            ("--syntax-property", "--code-property"),
            ("--syntax-meta", "--code-comment"),
        ] {
            if let Some(color) = self.variable(theirs) {
                set(name, color);
            }
        }
    }

    fn headings(&self, variables: &mut Variables) {
        let text = self.style(Part::BLOCK).font_size();
        for (part, color, size) in [
            (Part::H1, "--h1-color", "--h1-font-size"),
            (Part::H2, "--h2-color", "--h2-font-size"),
            (Part::H3, "--h3-color", "--h3-font-size"),
            (Part::H4, "--h4-color", "--h4-font-size"),
            (Part::H5, "--h5-color", "--h5-font-size"),
            (Part::H6, "--h6-color", "--h6-font-size"),
        ] {
            variables.push((color.into(), self.ink(part).to_string()));
            let share = self.style(part).font_size() / text;
            if share.is_finite() && share > 0. {
                let share = (share * 1000.).round() / 1000.;
                variables.push((size.into(), RelativeLength::em(share).to_string()));
            }
        }
        if let Some(weight) = self.style(Part::H2).get(Longhand::FontWeight) {
            variables.push(("--heading-font-weight".into(), weight.to_string()));
        }
    }

    fn fonts(&self, variables: &mut Variables) {
        for (name, part) in [
            ("--font-ui", Part::FILE_TITLE),
            ("--font-editor", Part::TEXT),
            ("--font-mono", Part::INLINE_CODE),
            ("--markdown-code-font-family", Part::CODE),
        ] {
            if let Some(Value::FontFamilies(families)) = self.style(part).get(Longhand::FontFamily)
                && let Some(families) = known(families)
            {
                variables.push((name.into(), families.to_string()));
            }
        }
    }

    /// Nodes of files that do not exist are often only fainter.
    fn graph(&self, variables: &mut Variables) {
        let faded = |part| {
            let color = self.color(part);
            let alpha = color.alpha * self.opacity(part);
            Color { alpha, ..color }
        };
        let focused = faded(Part::GRAPH_FOCUSED);
        let focused = match self.variable("--text-accent") == Some(focused) {
            true => "var(--accent)".to_owned(),
            false => focused.to_string(),
        };
        variables.extend([
            (
                "--graph-text".into(),
                self.ink(Part::GRAPH_TEXT).to_string(),
            ),
            ("--graph-line".into(), faded(Part::GRAPH_LINE).to_string()),
            ("--graph-node".into(), faded(Part::GRAPH_NODE).to_string()),
            (
                "--graph-node-unresolved".into(),
                faded(Part::GRAPH_UNRESOLVED).to_string(),
            ),
            ("--graph-node-focused".into(), focused),
            (
                "--graph-node-tag".into(),
                faded(Part::GRAPH_TAG).to_string(),
            ),
            (
                "--graph-node-attachment".into(),
                faded(Part::GRAPH_ATTACHMENT).to_string(),
            ),
        ]);
    }

    fn opacity(&self, part: Part) -> f32 {
        match self.style(part).get(Longhand::Opacity) {
            Some(Value::Number(opacity)) => opacity.clamp(0., 1.),
            _ => 1.,
        }
    }

    fn callouts(&self, variables: &mut Variables) {
        let note = self.background(Part::PREVIEW);
        for (part, color, background) in [
            (
                Part::NOTE_CALLOUT,
                "--callout-note-color",
                "--callout-note-bg",
            ),
            (
                Part::ABSTRACT_CALLOUT,
                "--callout-abstract-color",
                "--callout-abstract-bg",
            ),
            (
                Part::INFO_CALLOUT,
                "--callout-info-color",
                "--callout-info-bg",
            ),
            (
                Part::TODO_CALLOUT,
                "--callout-todo-color",
                "--callout-todo-bg",
            ),
            (Part::TIP_CALLOUT, "--callout-tip-color", "--callout-tip-bg"),
            (
                Part::SUCCESS_CALLOUT,
                "--callout-success-color",
                "--callout-success-bg",
            ),
            (
                Part::QUESTION_CALLOUT,
                "--callout-question-color",
                "--callout-question-bg",
            ),
            (
                Part::WARNING_CALLOUT,
                "--callout-warning-color",
                "--callout-warning-bg",
            ),
            (
                Part::FAILURE_CALLOUT,
                "--callout-failure-color",
                "--callout-failure-bg",
            ),
            (
                Part::DANGER_CALLOUT,
                "--callout-danger-color",
                "--callout-danger-bg",
            ),
            (Part::BUG_CALLOUT, "--callout-bug-color", "--callout-bug-bg"),
            (
                Part::EXAMPLE_CALLOUT,
                "--callout-example-color",
                "--callout-example-bg",
            ),
            (
                Part::QUOTE_CALLOUT,
                "--callout-quote-color",
                "--callout-quote-bg",
            ),
        ] {
            let theirs = self.color(part);
            variables.push((color.into(), theirs.to_string()));
            variables.push((background.into(), theirs.mix(note, 11.).to_string()));
        }
    }
}

/// The values of Pitaya's own theme, under names that no theme of Obsidian uses.
fn own_values(scheme: ColorScheme) -> String {
    let theme = Theme::builtin(scheme);
    let variables = theme.css_variables().into_iter();
    let variables: String = variables
        .map(|(name, value)| format!("--pitaya-{}: {value}; ", name.trim_start_matches('-')))
        .collect();
    let (hue, saturation, lightness) = hsl(theme.tokens.semantic.accent.default);
    format!(
        "@layer defaults {{ body {{ {variables} --accent-h: {hue:.1}; --accent-s: {saturation:.1}%; \
         --accent-l: {lightness:.1}% }} }}"
    )
}

fn hsl(color: Color) -> (f32, f32, f32) {
    let Color {
        red, green, blue, ..
    } = color;
    let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
    let (range, sum) = (most - least, most + least);
    if range == 0. {
        return (0., 0., sum * 50.);
    }
    let hue = if most == red {
        (green - blue) / range
    } else if most == green {
        (blue - red) / range + 2.
    } else {
        (red - green) / range + 4.
    };
    let saturation = range / (1. - (sum - 1.).abs());
    ((hue * 60.).rem_euclid(360.), saturation * 100., sum * 50.)
}

/// Themes and Obsidian write `??` where no font is chosen.
fn known(families: &FontFamilies) -> Option<FontFamilies> {
    let is_known = |family: &&FontFamily| !matches!(family, FontFamily::Named(it) if &**it == "??");
    let mut families = families.iter().filter(is_known).cloned();
    Some(FontFamilies::new(families.next()?, families))
}
