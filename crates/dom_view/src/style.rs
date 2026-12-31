//! Which style each node of a plugin's document has.

mod box_style;
mod handle;

use std::{cell::Cell, rc::Rc, sync::Arc};

use css::{
    ColorScheme, ComputedStyle, ElementState, Environment, Match, PseudoElement, Resolver,
    Stylesheet, Stylist, Value,
};
use plugin_host::dom::{Document, NodeId};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use ui::InstalledFonts;

pub(crate) use box_style::*;
pub(crate) use handle::Interaction;
use handle::{Dependence, Handle, Siblings};

use crate::Unsupported;

/// Elements with the same share have the same style, and so do their children when those are alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct ShareId(u32);

/// Everything that can decide over the style of an element, given the style of its parent.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ShareKey {
    parent: Option<ShareId>,
    tag: Arc<str>,
    class: Option<Arc<str>>,
    id: Option<Arc<str>>,
    style: Option<Arc<str>>,
    attributes: SmallVec<[(Arc<str>, Arc<str>); 2]>,
    state: ElementState,
    /// The rules that match an element for which the above is not enough, because of `:nth-child()`
    /// and the like.
    rules: Option<Box<[u64]>>,
}

struct Share {
    computed: ComputedStyle,
    styles: Rc<NodeStyles>,
}

/// The styles of an element and of what its rules insert into it.
#[derive(Clone, Debug)]
pub(crate) struct NodeStyles {
    pub(crate) own: Rc<BoxStyle>,
    pub(crate) before: Option<Rc<BoxStyle>>,
    pub(crate) after: Option<Rc<BoxStyle>>,
    pub(crate) placeholder: Option<Rc<BoxStyle>>,
}

impl NodeStyles {
    /// Whether replacing one by the other can change where anything is.
    pub(crate) fn has_layout_of(&self, other: &Self) -> bool {
        let part = |own: &Option<Rc<BoxStyle>>, other: &Option<Rc<BoxStyle>>| match (own, other) {
            (Some(own), Some(other)) => own.has_layout_of(other),
            (None, None) => true,
            _ => false,
        };
        self.own.has_layout_of(&other.own)
            && part(&self.before, &other.before)
            && part(&self.after, &other.after)
    }
}

#[derive(Clone)]
struct Styled {
    share: ShareId,
    styles: Rc<NodeStyles>,
    /// What decides over the style around the element and its ancestors.
    dependence: Dependence,
    /// The highest dependence in it.
    inner_dependence: Dependence,
}

/// How many shares to keep. Scripts that animate a `style` attribute would add them without end.
const MAX_SHARES: usize = 20_000;

pub(crate) struct Styles {
    /// Sheets of the application, which come before those of the document.
    application: Vec<Arc<Stylesheet>>,
    parsed: FxHashMap<Arc<str>, Arc<Stylesheet>>,
    texts: Vec<Arc<str>>,
    stylist: Arc<Stylist>,
    environment: Environment,
    fonts: InstalledFonts,
    shares: Vec<Share>,
    keys: FxHashMap<ShareKey, ShareId>,
    nodes: FxHashMap<NodeId, Styled>,
    unsupported: FxHashSet<Unsupported>,
}

impl Styles {
    pub(crate) fn new(fonts: InstalledFonts) -> Self {
        Self {
            application: Vec::new(),
            parsed: FxHashMap::default(),
            texts: Vec::new(),
            stylist: Arc::new(Stylist::new(Vec::new())),
            environment: Environment {
                viewport_width: 800.0,
                viewport_height: 600.0,
                color_scheme: ColorScheme::Light,
                font_size: 16.0,
            },
            fonts,
            shares: Vec::new(),
            keys: FxHashMap::default(),
            nodes: FxHashMap::default(),
            unsupported: FxHashSet::default(),
        }
    }

    pub(crate) fn set_application(
        &mut self,
        sheets: &[Arc<str>],
        environment: Environment,
        fonts: InstalledFonts,
    ) {
        self.fonts = fonts;
        let parse = |text: &Arc<str>| Arc::new(Stylesheet::parse("application", text));
        self.application = sheets.iter().map(parse).collect();
        self.environment = environment;
        self.restart();
    }

    pub(crate) fn environment(&self) -> Environment {
        self.environment
    }

    /// Takes the sheets that the document has now. Every style is resolved again when they differ
    /// from the last ones, which the answer tells.
    pub(crate) fn follow_sheets(&mut self, document: &Document) -> bool {
        let texts = document.style_sheets();
        if texts == self.texts {
            return false;
        }
        let mut parsed = FxHashMap::default();
        for text in &texts {
            let sheet = self.parsed.remove(text).unwrap_or_else(|| {
                let sheet = Stylesheet::parse("plugin", text);
                let issues = sheet.diagnostics().iter();
                self.unsupported
                    .extend(issues.filter_map(|found| Unsupported::from_issue(&found.issue)));
                if !sheet.font_faces().is_empty() {
                    let rule = Unsupported::AtRule("@font-face".into());
                    self.unsupported.insert(rule);
                }
                Arc::new(sheet)
            });
            parsed.insert(text.clone(), sheet);
        }
        self.parsed = parsed;
        self.texts = texts;
        self.restart();
        true
    }

    fn restart(&mut self) {
        let mut sheets = vec![plugin_host::browser_sheet()];
        sheets.extend(self.application.iter().cloned());
        sheets.extend(self.texts.iter().map(|text| self.parsed[text].clone()));
        self.stylist = Arc::new(Stylist::new(sheets));
        self.forget();
    }

    fn forget(&mut self) {
        self.shares.clear();
        self.keys.clear();
        self.nodes.clear();
    }

    pub(crate) fn unsupported(&self) -> &FxHashSet<Unsupported> {
        &self.unsupported
    }

    pub(crate) fn report(&mut self, unsupported: Unsupported) {
        self.unsupported.insert(unsupported);
    }

    pub(crate) fn stylist(&self) -> &Stylist {
        &self.stylist
    }

    pub(crate) fn get(&self, node: NodeId) -> Option<&Rc<NodeStyles>> {
        self.nodes.get(&node).map(|styled| &styled.styles)
    }

    pub(crate) fn remove(&mut self, node: NodeId) {
        self.nodes.remove(&node);
    }

    /// Whether a change of this attribute can matter to any style.
    pub(crate) fn depends_on_attribute(&self, name: &str) -> bool {
        const CONTROL: &[&str] = &["disabled", "checked", "placeholder", "value"];
        matches!(name, "class" | "style" | "id" | "hidden")
            || CONTROL.contains(&name)
            || self.stylist.depends_on_attribute(name)
    }

    /// The part of a node's state that selectors ask for.
    pub(crate) fn state(
        &self,
        document: &Document,
        interaction: &Interaction,
        node: NodeId,
    ) -> ElementState {
        let (dependence, siblings) = (Cell::default(), Siblings::default());
        Handle::new(document, interaction, &dependence, &siblings, node)
            .map(|handle| self.stylist.state_that_matters(&handle))
            .unwrap_or_default()
    }

    /// Styles a node and what is inside of it, as far as it shows and has no style yet.
    pub(crate) fn resolve(&mut self, document: &Document, interaction: &Interaction, root: NodeId) {
        if self.shares.len() > MAX_SHARES {
            self.forget();
        }
        let stylist = self.stylist.clone();
        let mut pass = Pass::new(self, &stylist, document, interaction);
        let mut ancestors = Vec::new();
        let mut next = root;
        while next != NodeId::DOCUMENT && !pass.styles.nodes.contains_key(&next) {
            ancestors.push(next);
            next = document
                .get(next)
                .map_or(NodeId::DOCUMENT, |node| node.parent);
        }
        for ancestor in ancestors.into_iter().rev() {
            pass.style(ancestor);
        }
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            let is_hidden = pass
                .styles
                .get(node)
                .is_none_or(|styles| styles.own.display == Display::None);
            if is_hidden {
                continue;
            }
            for child in document.children(node) {
                if document.element(*child).is_none() {
                    continue;
                }
                if !pass.styles.nodes.contains_key(child) {
                    pass.style(*child);
                }
                pending.push(*child);
            }
        }
        pass.finish();
    }

    /// Styles nodes again after something changed, and what is inside of them as far as that can
    /// have changed too. Returns the nodes whose style is a different one, with the old one.
    pub(crate) fn restyle(
        &mut self,
        document: &Document,
        interaction: &Interaction,
        changed: Vec<(NodeId, Cause)>,
    ) -> Vec<(NodeId, Rc<NodeStyles>)> {
        let stylist = self.stylist.clone();
        let mut pass = Pass::new(self, &stylist, document, interaction);
        let mut pending = changed;
        let mut differing = Vec::new();
        let mut restyled = FxHashSet::default();
        let mut entered = FxHashSet::default();
        while let Some((node, cause)) = pending.pop() {
            let Some(old) = pass.styles.nodes.get(&node).cloned() else {
                continue;
            };
            let affected = match cause {
                Cause::Itself => Dependence::Nothing,
                Cause::Children => Dependence::Count,
                Cause::Contents => Dependence::Others,
            };
            let mut has_new_share = false;
            if old.dependence >= affected && restyled.insert(node) {
                pass.style(node);
                if let Some(new) = pass.styles.nodes.get_mut(&node) {
                    new.inner_dependence = old.inner_dependence;
                    has_new_share = new.share != old.share;
                    if !Rc::ptr_eq(&new.styles, &old.styles) {
                        differing.push((node, old.styles.clone()));
                    }
                }
            }
            let cause = match cause {
                _ if has_new_share => Cause::Itself,
                // What a selector finds out about siblings of an ancestor.
                Cause::Itself => Cause::Contents,
                cause => cause,
            };
            let reaches_children = match cause {
                Cause::Itself => true,
                Cause::Children => old.inner_dependence >= Dependence::Count,
                Cause::Contents => old.inner_dependence >= Dependence::Others,
            };
            if reaches_children && entered.insert((node, cause)) {
                let children = document.children(node).iter();
                pending.extend(children.map(|child| (*child, cause)));
            }
        }
        pass.finish();
        differing
    }
}

/// Why the style of a node may be another one now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Cause {
    /// Its attributes, its state or the style around it changed.
    Itself,
    /// It has other children, which count for them and for itself.
    Children,
    /// Something in it changed, which can count for its siblings.
    Contents,
}

/// One walk over the document. It shares what resolving one element has in common with the next.
struct Pass<'a> {
    styles: &'a mut Styles,
    stylist: &'a Stylist,
    resolver: Resolver<'a>,
    document: &'a Document,
    interaction: &'a Interaction,
    siblings: Siblings,
}

impl<'a> Pass<'a> {
    fn new(
        styles: &'a mut Styles,
        stylist: &'a Stylist,
        document: &'a Document,
        interaction: &'a Interaction,
    ) -> Self {
        Self {
            resolver: Resolver::new(stylist, styles.environment),
            styles,
            stylist,
            document,
            interaction,
            siblings: Siblings::default(),
        }
    }

    fn finish(self) {
        let issues = self.resolver.diagnostics().iter();
        let unsupported = issues.filter_map(|found| Unsupported::from_issue(&found.issue));
        self.styles.unsupported.extend(unsupported);
    }

    fn style(&mut self, node: NodeId) {
        let dependence = Cell::default();
        let siblings = std::mem::take(&mut self.siblings);
        if let Some(handle) = Handle::new(
            self.document,
            self.interaction,
            &dependence,
            &siblings,
            node,
        ) {
            let share = self.share(&handle, &dependence);
            let styled = Styled {
                share,
                styles: self.styles.shares[share.0 as usize].styles.clone(),
                dependence: dependence.get(),
                inner_dependence: Dependence::Nothing,
            };
            self.mark_ancestors(node, styled.dependence);
            self.styles.nodes.insert(node, styled);
        }
        self.siblings = siblings;
    }

    fn mark_ancestors(&mut self, node: NodeId, dependence: Dependence) {
        let mut next = self.document.get(node).map(|node| node.parent);
        while let Some(ancestor) = next {
            let Some(styled) = self.styles.nodes.get_mut(&ancestor) else {
                return;
            };
            if styled.inner_dependence >= dependence {
                return;
            }
            styled.inner_dependence = dependence;
            next = self.document.get(ancestor).map(|node| node.parent);
        }
    }

    fn key(&self, handle: &Handle<'_>) -> ShareKey {
        let element = handle.element();
        let attribute = |name: &str| element.attributes.get(name).cloned();
        let parent = self
            .document
            .get(handle.id())
            .and_then(|node| self.styles.nodes.get(&node.parent));
        ShareKey {
            parent: parent.map(|parent| parent.share),
            tag: element.tag.clone(),
            class: attribute("class"),
            id: attribute("id").filter(|id| self.stylist.depends_on_id(id)),
            style: attribute("style"),
            attributes: element
                .attributes
                .iter()
                .filter(|(name, _)| {
                    &***name != "class"
                        && &***name != "style"
                        && self.stylist.depends_on_attribute(name)
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            state: self.stylist.state_that_matters(handle),
            rules: None,
        }
    }

    /// Finds or makes the share of an element. `dependence` tells what around the
    /// element had a say, which is the same for all elements with the same key.
    fn share(&mut self, handle: &Handle<'_>, dependence: &Cell<Dependence>) -> ShareId {
        let mut key = self.key(handle);
        dependence.set(Dependence::Nothing);
        if let Some(share) = self.styles.keys.get(&key) {
            return *share;
        }
        let parts = [
            None,
            Some(PseudoElement::Before),
            Some(PseudoElement::After),
            Some(PseudoElement::Placeholder),
        ];
        let matches = parts.map(|part| self.resolver.matches_of(handle, part));
        if dependence.get() > Dependence::Nothing {
            let separator = [u64::MAX];
            let rules = matches.iter().flat_map(|part| {
                let part = part.iter().map(Match::rule_key);
                part.chain(separator).collect::<Vec<_>>()
            });
            key.rules = Some(rules.collect());
            if let Some(share) = self.styles.keys.get(&key) {
                return *share;
            }
        }
        let share = ShareId(self.styles.shares.len() as u32);
        let new = self.resolve(&key, &matches);
        self.styles.shares.push(new);
        self.styles.keys.insert(key, share);
        share
    }

    fn resolve(&mut self, key: &ShareKey, matches: &[Vec<Match<'a>>; 4]) -> Share {
        let parent = key
            .parent
            .map(|parent| &self.styles.shares[parent.0 as usize]);
        let parent_style = parent.map(|parent| &parent.computed);
        let parent_text = parent.map(|parent| parent.styles.own.text.clone());
        let [own, parts @ ..] = matches;
        let computed = match &key.style {
            Some(style) => {
                let sheet = Stylesheet::parse_style_attribute("style", style);
                let mut resolver = Resolver::new(self.stylist, self.styles.environment);
                let computed = resolver.cascade_with(own, Some(&sheet), parent_style);
                let issues = sheet.diagnostics().iter().chain(resolver.diagnostics());
                let unsupported: Vec<_> = issues
                    .filter_map(|found| Unsupported::from_issue(&found.issue))
                    .collect();
                self.styles.unsupported.extend(unsupported);
                computed
            }
            None => self.resolver.cascade(own, parent_style),
        };
        let mut rejected = Vec::new();
        let own = {
            let mut reject = |longhand: css::Longhand, value: &Value| {
                rejected.push(Unsupported::value(longhand, value));
            };
            let converter = Converter::new(&computed, &self.styles.fonts, &mut reject);
            Rc::new(converter.convert(parent_text.as_deref()))
        };
        let mut part = |matches: &Vec<Match<'a>>| {
            if matches.is_empty() {
                return None;
            }
            let style = self.resolver.cascade(matches, Some(&computed));
            let mut reject = |longhand: css::Longhand, value: &Value| {
                rejected.push(Unsupported::value(longhand, value));
            };
            let converter = Converter::new(&style, &self.styles.fonts, &mut reject);
            Some(Rc::new(converter.convert(Some(&own.text))))
        };
        let [before, after, placeholder] = parts.each_ref().map(&mut part);
        self.styles.unsupported.extend(rejected);
        Share {
            computed,
            styles: Rc::new(NodeStyles {
                own,
                before,
                after,
                placeholder,
            }),
        }
    }
}
