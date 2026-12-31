use std::borrow::Cow;

use css::{Color, Gradient, Keyword, Longhand, Value};

use super::convert::{LEAST_CONTRAST, LEAST_VISIBLE_CONTRAST, Page};
use super::page::Part;

/// What a rule takes over from a part.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Takes {
    Text,
    Box,
    Both,
}

/// The parts that a theme of Pitaya reaches with a selector and not with a variable.
const RULES: [(&str, Part, Takes); 20] = [
    (".app-ribbon", Part::RIBBON, Takes::Box),
    (
        ".file-tree-item[data-kind='file'][aria-selected='false']",
        Part::FILE_TITLE,
        Takes::Both,
    ),
    (
        ".file-tree-item[data-kind='folder']",
        Part::FOLDER_TITLE,
        Takes::Both,
    ),
    (
        ".file-tree-item.active[data-kind='file']",
        Part::ACTIVE_FILE_TITLE,
        Takes::Both,
    ),
    (".app-right-sidebar", Part::RIGHT_SPLIT, Takes::Box),
    (".icon-button", Part::ICON_BUTTON, Takes::Both),
    (
        ".search-result[aria-selected='false']",
        Part::SEARCH_MATCH,
        Takes::Both,
    ),
    (
        "[data-slot='command-item'][aria-selected='false']",
        Part::SUGGESTION,
        Takes::Both,
    ),
    (
        "[data-slot='command-item'][aria-selected='true']",
        Part::SELECTED_SUGGESTION,
        Takes::Both,
    ),
    (".settings-window", Part::SETTINGS_TAB, Takes::Box),
    (".settings-sidebar", Part::SETTINGS_TABS, Takes::Box),
    (".settings-section", Part::SETTINGS_ITEMS, Takes::Box),
    ("[data-slot='input']", Part::INPUT, Takes::Both),
    (
        "[data-slot='switch'][data-state='unchecked']",
        Part::TOGGLE,
        Takes::Box,
    ),
    (
        "[data-slot='switch'][data-state='checked']",
        Part::ENABLED_TOGGLE,
        Takes::Box,
    ),
    (".note-property-name", Part::PROPERTY_NAME, Takes::Text),
    (".note-property-value", Part::PROPERTY_VALUE, Takes::Both),
    (".note-embed", Part::EMBED, Takes::Both),
    (".callout", Part::NOTE_CALLOUT, Takes::Box),
    (".callout-title", Part::CALLOUT_TITLE, Takes::Text),
];

/// The parts that have a variable for their color, and the last one around each that can have the
/// gradient that shows in it.
const GRADIENTS: [(&str, Part, Part); 12] = [
    (".app-sidebar", Part::FILE_LIST, Part::LEFT_SPLIT),
    (".markdown-surface", Part::PREVIEW, Part::ROOT_SPLIT),
    (".tab-bar", Part::TAB_BAR, Part::TAB_BAR),
    (
        ".tab-trigger[data-state='active']",
        Part::ACTIVE_TAB,
        Part::ACTIVE_TAB,
    ),
    (".markdown-surface h1", Part::H1, Part::H1),
    (".markdown-surface h2", Part::H2, Part::H2),
    (".markdown-surface h3", Part::H3, Part::H3),
    (".markdown-surface h4", Part::H4, Part::H4),
    (".markdown-surface h5", Part::H5, Part::H5),
    (".markdown-surface h6", Part::H6, Part::H6),
    (
        "[data-slot='dialog-content'][role='dialog']",
        Part::MODAL,
        Part::MODAL,
    ),
    ("[data-command-surface]", Part::PROMPT, Part::PROMPT),
];

/// The parts that react to the pointer.
const HOVERS: [(&str, Part); 6] = [
    (
        ".file-tree-item[data-kind='file'][aria-selected='false']:hover",
        Part::FILE_TITLE,
    ),
    (
        ".file-tree-item[data-kind='folder']:hover",
        Part::FOLDER_TITLE,
    ),
    (".icon-button:hover", Part::ICON_BUTTON),
    (".markdown-tag:hover, .cm-tag:hover", Part::TAG),
    (".markdown-surface tbody tr:hover", Part::TABLE_ROW),
    (
        ".task-checkbox[data-state='unchecked']:hover",
        Part::CHECKBOX,
    ),
];

const CORNERS: [Longhand; 4] = [
    Longhand::BorderTopLeftRadius,
    Longhand::BorderTopRightRadius,
    Longhand::BorderBottomRightRadius,
    Longhand::BorderBottomLeftRadius,
];

/// How much of the text color the row that is selected has behind it, in percent.
const SELECTED: f32 = 12.;

/// The width, the style and the color of each side.
const SIDES: [[Longhand; 3]; 4] = [
    [
        Longhand::BorderTopWidth,
        Longhand::BorderTopStyle,
        Longhand::BorderTopColor,
    ],
    [
        Longhand::BorderRightWidth,
        Longhand::BorderRightStyle,
        Longhand::BorderRightColor,
    ],
    [
        Longhand::BorderBottomWidth,
        Longhand::BorderBottomStyle,
        Longhand::BorderBottomColor,
    ],
    [
        Longhand::BorderLeftWidth,
        Longhand::BorderLeftStyle,
        Longhand::BorderLeftColor,
    ],
];

impl Page {
    /// The rules for what this page shows in another way than the one without a theme.
    pub(super) fn rules(&self, defaults: &Self) -> Vec<Rule> {
        let rules = RULES.iter().filter_map(|(selector, part, takes)| {
            let mut declarations = Declarations::default();
            let fill = (*takes != Takes::Text).then(|| self.fill_of(*part, defaults));
            if *takes != Takes::Box {
                self.text_of(*part, defaults, fill.as_ref(), &mut declarations);
            }
            if let Some(fill) = fill {
                self.box_of(*part, defaults, fill, &mut declarations);
            }
            declarations.rule(selector)
        });
        let pictures = self.picture_rules();
        let gradients = self.gradients();
        let gradients = gradients.filter(|gradient| {
            let mut places = pictures.iter().map(|picture| picture.selector);
            !places.any(|place| place == gradient.selector)
        });
        let gradients: Vec<_> = gradients.collect();
        rules
            .chain(self.open_checkbox(defaults))
            .chain(gradients)
            .chain(pictures)
            .chain(self.hovers(defaults))
            .chain(self.checked_checkbox(defaults))
            .chain(self.thumbs(defaults))
            .collect()
    }

    /// The application of Obsidian has no gradients in these parts.
    fn gradients(&self) -> impl Iterator<Item = Rule> {
        GRADIENTS.iter().filter_map(|(selector, part, last)| {
            let gradient = self.gradient(*part, *last)?;
            let mut declarations = Declarations::default();
            if self.can_be_read_on(gradient, *part) {
                declarations.set(Longhand::BackgroundImage, gradient);
            }
            declarations.rule(selector)
        })
    }

    fn can_be_read_on(&self, gradient: Gradient, part: Part) -> bool {
        let text = match part {
            Part::PREVIEW => self.text(),
            _ => self.color(part),
        };
        let around = part.parent().unwrap_or(part);
        gradient.samples().iter().all(|color| {
            let ground = self.flatten(vec![*color, self.background(around)]);
            ground.contrast(self.flatten(vec![text, ground])) >= LEAST_CONTRAST
        })
    }

    /// The rules for what looks different under the pointer.
    fn hovers(&self, defaults: &Self) -> Vec<Rule> {
        let (hovered, defaults_hovered) = (self.hovered(), defaults.hovered());
        let rules = HOVERS.iter().filter_map(|(selector, part)| {
            let mut declarations = Declarations::default();
            let ground = hovered.background(*part);
            let mut set = |property, color: &dyn Fn(&Self) -> Color, is_readable: bool| {
                let (rest, hover) = (color(self), color(&hovered));
                let before = (color(defaults), color(&defaults_hovered));
                if rest != hover && (rest, hover) != before && is_readable {
                    declarations.set(property, hover);
                }
            };
            let text = hovered.color(*part);
            let accent = hovered.accent_of(*part);
            let is_readable = text.contrast(ground) >= LEAST_CONTRAST;
            let accent = accent.filter(|_| is_readable);
            let is_readable = is_readable && accent.is_none();
            set(Longhand::Color, &|page| page.color(*part), is_readable);
            let gradient = hovered.own_gradient(*part).filter(|gradient| {
                *part != Part::CHECKBOX && hovered.can_be_read_on(*gradient, *part)
            });
            set(
                Longhand::BackgroundColor,
                &|page| page.own_background(*part),
                is_readable && gradient.is_none(),
            );
            if let Some(accent) = accent
                && self.accent_of(*part) != Some(accent)
                && defaults_hovered.accent_of(*part).is_none()
            {
                declarations.set(Longhand::BackgroundColor, accent);
                if *part != Part::CHECKBOX {
                    declarations.set(Longhand::Color, ON_ACCENT);
                }
            }
            let rest = self.own_gradient(*part);
            if gradient != rest {
                let image = gradient.map_or("none".to_owned(), |gradient| gradient.to_string());
                declarations.set(Longhand::BackgroundImage, image);
            }
            if *part == Part::CHECKBOX {
                let border = |page: &Self| page.side(*part, SIDES[0]).map(|(_, _, color)| color);
                let (rest, hover) = (border(self), border(&hovered));
                let is_new = (rest, hover) != (border(defaults), border(&defaults_hovered));
                if let Some(color) = hover.filter(|_| is_new && rest != hover) {
                    declarations.set_named("border-color", color);
                }
            }
            declarations.rule(selector)
        });
        rules.collect()
    }

    /// The variable of Pitaya for the background of a part, when that is an accent.
    fn accent_of(&self, part: Part) -> Option<&'static str> {
        let own = self.own_background(part);
        let is = |name| own.alpha == 1. && self.variable(name) == Some(own);
        if is("--interactive-accent-hover") {
            return Some(ACCENT_HOVER);
        }
        is("--interactive-accent").then_some(ACCENT)
    }

    /// `fill` is what Pitaya gets behind the text, where that is not the background of the page.
    fn text_of(&self, part: Part, defaults: &Self, fill: Option<&Fill>, to: &mut Declarations) {
        let around = part.parent().unwrap_or(part);
        let background = match fill {
            // Pitaya marks what is selected by itself.
            Some(Fill::None)
                if matches!(part, Part::ACTIVE_FILE_TITLE | Part::SELECTED_SUGGESTION) =>
            {
                self.text().mix(self.background(around), SELECTED)
            }
            Some(Fill::None) => self.background(around),
            _ => self.background(part),
        };
        let color = self.flatten(vec![self.color(part), background]);
        let color = color.readable_on(background, LEAST_CONTRAST);
        let is_plain = match part {
            // Each kind of callout has a color of its own, which Pitaya knows by variables.
            Part::CALLOUT_TITLE => self.color(part) == self.color(Part::NOTE_CALLOUT),
            Part::PROPERTY_NAME => false,
            _ => self.color(part) == self.color(Part::TEXT),
        };
        let is_new = self.color(part) != defaults.color(part) && !is_plain;
        let hides_text = matches!(fill, Some(Fill::Color(_)))
            && background.contrast(self.text()) < LEAST_CONTRAST;
        if matches!(fill, Some(Fill::Accent)) {
            to.set(Longhand::Color, ON_ACCENT);
        } else if is_new || hides_text {
            to.set(Longhand::Color, color);
        }
        for property in [Longhand::FontWeight, Longhand::FontStyle] {
            if self.style(part).get(property) != self.style(Part::BODY).get(property) {
                self.changed(part, property, defaults, to);
            }
        }
    }

    fn box_of(&self, part: Part, defaults: &Self, fill: Fill, to: &mut Declarations) {
        match fill {
            Fill::Gradient(gradient) => to.set(Longhand::BackgroundImage, gradient),
            Fill::Color(color) => to.set(Longhand::BackgroundColor, color),
            Fill::Accent => to.set(Longhand::BackgroundColor, ACCENT),
            Fill::None => {}
        }
        self.corners_of(part, defaults, to);
        self.changed(part, Longhand::BoxShadow, defaults, to);
        self.borders_of(part, defaults, to);
    }

    fn fill_of(&self, part: Part, defaults: &Self) -> Fill {
        let gradient = self.own_gradient(part).filter(|gradient| match part {
            Part::CHECKBOX | Part::CHECKED_CHECKBOX => false,
            Part::NOTE_CALLOUT => gradient.angle.rem_euclid(180.) == 90.,
            Part::TOGGLE | Part::ENABLED_TOGGLE => true,
            _ => self.can_be_read_on(*gradient, part),
        });
        if let Some(gradient) = gradient {
            return Fill::Gradient(gradient);
        }
        let own = self.own_background(part);
        if self.variable("--interactive-accent") == Some(own) {
            let is_new = self.new_background(part, defaults).is_some() && own.alpha == 1.;
            return match is_new && has_own_text(part) {
                true => Fill::Accent,
                // Pitaya has it there by itself, or cannot change the text with it.
                false => Fill::None,
            };
        }
        let background = self.new_background(part, defaults);
        background.map_or(Fill::None, Fill::Color)
    }

    /// The background that a part has of its own, unless what is around it has it too.
    fn new_background(&self, part: Part, defaults: &Self) -> Option<Color> {
        let own = self.own_background(part);
        let is_of_kind = part == Part::NOTE_CALLOUT && self.is_of_kind(own);
        if own == defaults.own_background(part) || is_of_kind {
            return None;
        }
        let around = part.parent().map(|parent| self.background(parent));
        let is_seen = around != Some(self.background(part));
        let was_seen = defaults.own_background(part).alpha > 0.;
        let shown = match part {
            // What is around these two in Obsidian is not what is around them here.
            Part::RIBBON => self.background(part) != self.surface(Part::FILE_LIST),
            Part::RIGHT_SPLIT => true,
            _ => is_seen || was_seen,
        };
        let has_text = !matches!(
            part,
            Part::TOGGLE | Part::ENABLED_TOGGLE | Part::CHECKBOX | Part::CHECKED_CHECKBOX
        );
        let background = self.background(part);
        let own_text = self.flatten(vec![self.color(part), background]);
        let is_readable = background.contrast(self.text()) >= LEAST_CONTRAST
            || (has_own_text(part) && background.contrast(own_text) >= LEAST_CONTRAST);
        (shown && (is_readable || !has_text)).then_some(own)
    }

    fn borders_of(&self, part: Part, defaults: &Self, to: &mut Declarations) {
        let border = |page: &Self| SIDES.map(|side| page.side(part, side));
        let (theirs, before) = (border(self), border(defaults));
        if theirs == before {
            return;
        }
        let ink = |color: Color| match part == Part::NOTE_CALLOUT && self.is_of_kind(color) {
            true => "currentcolor".to_owned(),
            false => color.to_string(),
        };
        let [first, others @ ..] = &theirs;
        if others.iter().all(|side| side == first) {
            return match first {
                Some((width, line, color)) => {
                    to.set_named("border", format!("{width} {line} {}", ink(*color)));
                }
                None => to.set_named("border", "none"),
            };
        }
        for (properties, side) in SIDES.iter().zip(theirs) {
            let [width, style, color] = *properties;
            match side {
                Some((thickness, line, paint)) => {
                    to.set(width, thickness);
                    to.set(style, line);
                    to.set(color, ink(paint));
                }
                None => to.set(width, "0px"),
            }
        }
    }

    /// Whether a color is the one that a kind of callout gives, more or less transparent.
    fn is_of_kind(&self, color: Color) -> bool {
        let alpha = color.alpha;
        let kind = self.color(Part::NOTE_CALLOUT);
        color == Color { alpha, ..kind }
    }

    fn corners_of(&self, part: Part, defaults: &Self, to: &mut Declarations) {
        let corners = |page: &Self| CORNERS.map(|corner| page.style(part).get(corner).cloned());
        let theirs = corners(self);
        let [first, others @ ..] = &theirs;
        if theirs != corners(defaults) && others.iter().all(|corner| corner == first) {
            let radius = first.as_ref().map_or("0px".to_owned(), Value::to_string);
            return to.set_named("border-radius", radius);
        }
        for corner in CORNERS {
            self.changed(part, corner, defaults, to);
        }
    }

    /// The width, the style and the color of a side that shows.
    fn side(
        &self,
        part: Part,
        [width, style, color]: [Longhand; 3],
    ) -> Option<(String, Keyword, Color)> {
        let styles = self.style(part);
        let line = match styles.get(style)? {
            Value::Keyword(Keyword::None | Keyword::Hidden) => return None,
            Value::Keyword(line) => *line,
            _ => return None,
        };
        let width = match styles.get(width)? {
            Value::Length(length) if length.px > 0. => length.to_string(),
            _ => return None,
        };
        let color = match styles.get(color) {
            Some(Value::Color(color)) => *color,
            _ => self.color(part),
        };
        (color.alpha > 0.).then_some((width, line, color))
    }

    /// Takes a property over when the theme changes it.
    fn changed(&self, part: Part, property: Longhand, defaults: &Self, to: &mut Declarations) {
        let theirs = self.style(part).get(property);
        let before = defaults.style(part).get(property);
        if theirs == before {
            return;
        }
        match theirs {
            Some(value) => to.set(property, value),
            None => to.set(property, "initial"),
        }
    }

    /// The box of an open task always shows, and never looks like the one of a task that is done.
    fn open_checkbox(&self, defaults: &Self) -> Option<Rule> {
        let part = Part::CHECKBOX;
        let note = self.background(part.parent()?);
        let stands_out = |color: Color, least: f32| {
            let color = self.flatten(vec![color, note]);
            color.contrast(note) >= least
        };
        let mut declarations = Declarations::default();
        let fill = match self.fill_of(part, defaults) {
            Fill::Color(color) if stands_out(color, LEAST_CONTRAST) => Fill::None,
            fill => fill,
        };
        let is_filled =
            matches!(&fill, Fill::Color(color) if stands_out(*color, LEAST_VISIBLE_CONTRAST));
        let border = self.side(part, SIDES[0]);
        let has_border =
            matches!(&border, Some((_, _, color)) if stands_out(*color, LEAST_VISIBLE_CONTRAST));
        let color = self.variable("--background-modifier-border-hover");
        let own = self.flatten(vec![color.unwrap_or(note), note]);
        if is_filled || has_border {
            self.box_of(part, defaults, fill, &mut declarations);
        } else {
            if let Fill::Color(color) = fill {
                declarations.set(Longhand::BackgroundColor, color);
            }
            self.corners_of(part, defaults, &mut declarations);
        }
        // Without a border here, Pitaya draws its own.
        let is_new = border != defaults.side(part, SIDES[0]);
        let shows_own = !has_border || (!is_new && !stands_out(own, LEAST_VISIBLE_CONTRAST));
        if !is_filled && shows_own {
            let color = own.readable_on(note, LEAST_VISIBLE_CONTRAST);
            declarations.set_named("border", format!("1px solid {color}"));
        }
        declarations.rule(".task-checkbox[data-state='unchecked']")
    }

    /// The mark of a task is a shape in the color of a variable. Themes without a box around it
    /// draw one of their own, which is not known.
    fn checked_checkbox(&self, defaults: &Self) -> Option<Rule> {
        let part = Part::CHECKED_CHECKBOX;
        let mut declarations = Declarations::default();
        let fill = self.fill_of(part, defaults);
        let has_fill = matches!(fill, Fill::Color(_));
        self.box_of(part, defaults, fill, &mut declarations);
        let ground = self.background(part);
        let shown = |color: Color| self.flatten(vec![color, ground]);
        let color = |name| self.variable::<Color>(name).map(shown);
        let is_seen = |mark: &Color| mark.contrast(ground) >= LEAST_CONTRAST;
        let mark = color("--checkbox-marker-color").filter(is_seen);
        let accent = color("--interactive-accent").filter(is_seen);
        let is_bare = ground == self.background(Part::DONE_TASK);
        let default = defaults.variable("--checkbox-marker-color");
        match mark {
            Some(mark) if has_fill || default != Some(mark) => {
                declarations.set(Longhand::Color, mark);
            }
            None if has_fill && is_bare && accent.is_some() => {
                declarations.set(Longhand::Color, ACCENT_ON_PAGE);
            }
            None if has_fill => {
                let ink = accent.unwrap_or(self.text().readable_on(ground, LEAST_CONTRAST));
                declarations.set(Longhand::Color, ink);
            }
            _ => {}
        }
        declarations.rule(".task-checkbox[data-state='checked']")
    }

    /// Browsers draw these without an element of the page, so only their variables are known.
    fn thumbs(&self, defaults: &Self) -> impl Iterator<Item = Rule> {
        let changed = |name: &str| {
            let color = self.variable::<Color>(name)?;
            (defaults.variable(name) != Some(color)).then_some(color)
        };
        let rule = |selector, name| {
            let mut declarations = Declarations::default();
            if let Some(color) = changed(name) {
                declarations.set(Longhand::BackgroundColor, color);
            }
            declarations.rule(selector)
        };
        let rules = [
            rule("[data-slot='switch-thumb']", "--toggle-thumb-color"),
            rule("[data-slot='slider-track']", "--slider-track-background"),
        ];
        rules.into_iter().flatten()
    }
}

/// Whether the rule of a part sets the color of its text too.
fn has_own_text(part: Part) -> bool {
    let mut rules = RULES.iter();
    rules.any(|(_, own, takes)| *own == part && *takes == Takes::Both)
}

/// What a part gets behind it.
enum Fill {
    /// What Pitaya draws there.
    None,
    /// The accent, also when the person changes it.
    Accent,
    Color(Color),
    Gradient(Gradient),
}

const ACCENT: &str = "var(--accent)";
const ACCENT_HOVER: &str = "var(--accent-hover)";
/// The accent, moved as far from the page as it takes to be seen there.
const ACCENT_ON_PAGE: &str = "var(--border-focus)";
const ON_ACCENT: &str = "var(--text-on-accent)";

/// What a selector of Pitaya gets from the theme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Rule {
    pub selector: &'static str,
    pub declarations: Vec<Declaration>,
}

/// A property or a variable, and its value.
pub(super) type Declaration = (Cow<'static, str>, String);

#[derive(Default)]
struct Declarations(Vec<Declaration>);

impl Declarations {
    fn set(&mut self, property: Longhand, value: impl ToString) {
        self.set_named(property.name(), value);
    }

    fn set_named(&mut self, property: &'static str, value: impl ToString) {
        self.0.push((property.into(), value.to_string()));
    }

    fn rule(self, selector: &'static str) -> Option<Rule> {
        let declarations = self.0;
        (!declarations.is_empty()).then_some(Rule {
            selector,
            declarations,
        })
    }
}
