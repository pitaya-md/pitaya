use std::{iter, sync::LazyLock};

use css::{ColorScheme, ElementState};

/// An element of the page that Obsidian shows, as far as themes style something that Pitaya has too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Part(usize);

struct Markup {
    parent: Option<Part>,
    /// The names of the tag and then of the classes, as in a selector.
    selector: &'static str,
    attribute: Option<(&'static str, &'static str)>,
}

macro_rules! parts {
    ($($part:ident $(in $parent:ident)? $selector:literal $([$name:literal = $value:literal])?;)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[derive(Clone, Copy)]
        enum Index { $($part,)* }

        impl Part {
            $(pub(super) const $part: Self = Self(Index::$part as usize);)*
            pub(super) const COUNT: usize = [$(Self::$part,)*].len();
        }

        const MARKUP: [Markup; Part::COUNT] = [$(Markup {
            parent: parts!(@option $(Part::$parent)?),
            selector: $selector,
            attribute: parts!(@option $(($name, $value))?),
        },)*];
    };
    (@option) => { None };
    (@option $value:expr) => { Some($value) };
}

/// The name of the tag and then the classes of each part.
static NAMES: LazyLock<Vec<Vec<&'static str>>> = LazyLock::new(|| {
    let selectors = MARKUP.iter().map(|markup| markup.selector);
    selectors
        .map(|selector| selector.split('.').collect())
        .collect()
});

// A parent comes before what is in it.
parts! {
    ROOT "html";
    BODY in ROOT "body.obsidian-app.is-focused.show-inline-title.show-view-header";
    APP in BODY "div.app-container";
    MAIN in APP "div.horizontal-main-container";
    WORKSPACE in MAIN "div.workspace.is-left-sidedock-open";

    RIBBON in WORKSPACE "div.workspace-ribbon.side-dock-ribbon.mod-left";
    LEFT_SPLIT in WORKSPACE "div.workspace-split.mod-horizontal.mod-sidedock.mod-left-split";
    LEFT_TABS in LEFT_SPLIT "div.workspace-tabs.mod-top.mod-top-left-space";
    LEFT_LEAF in LEFT_TABS "div.workspace-leaf";
    FILES in LEFT_LEAF "div.workspace-leaf-content" ["data-type" = "file-explorer"];
    FILE_LIST in FILES "div.nav-files-container.node-insert-event";
    FILE in FILE_LIST "div.tree-item.nav-file";
    FILE_TITLE in FILE "div.tree-item-self.nav-file-title.tappable.is-clickable";
    ACTIVE_FILE_TITLE in FILE
        "div.tree-item-self.nav-file-title.tappable.is-clickable.is-active.mod-active";
    FOLDER in FILE_LIST "div.tree-item.nav-folder";
    FOLDER_TITLE in FOLDER "div.tree-item-self.nav-folder-title.is-clickable.mod-collapsible";

    // The same rows as above, only for their icons. Here the page is as deep as in Obsidian, where
    // themes give each row a color by its place, and Pitaya has one for all.
    ROWS in FILE_LIST "div";
    ROW in ROWS "div.tree-item.nav-file";
    ROW_TITLE in ROW "div.tree-item-self.nav-file-title.tappable.is-clickable"
        ["data-path" = "Note.md"];
    ROW_NAME in ROW_TITLE "div.tree-item-inner.nav-file-title-content";
    OPEN_FOLDER in ROWS "div.tree-item.nav-folder";
    OPEN_FOLDER_TITLE in OPEN_FOLDER
        "div.tree-item-self.nav-folder-title.is-clickable.mod-collapsible";
    OPEN_FOLDER_ARROW in OPEN_FOLDER_TITLE "div.tree-item-icon.collapse-icon";
    OPEN_FOLDER_ARROW_SVG in OPEN_FOLDER_ARROW "svg.svg-icon.right-triangle";
    OPEN_FOLDER_NAME in OPEN_FOLDER_TITLE "div.tree-item-inner.nav-folder-title-content";
    CLOSED_FOLDER in ROWS "div.tree-item.nav-folder.is-collapsed";
    CLOSED_FOLDER_TITLE in CLOSED_FOLDER
        "div.tree-item-self.nav-folder-title.is-clickable.mod-collapsible.is-collapsed";
    CLOSED_FOLDER_ARROW in CLOSED_FOLDER_TITLE "div.tree-item-icon.collapse-icon.is-collapsed";
    CLOSED_FOLDER_ARROW_SVG in CLOSED_FOLDER_ARROW "svg.svg-icon.right-triangle";
    CLOSED_FOLDER_NAME in CLOSED_FOLDER_TITLE "div.tree-item-inner.nav-folder-title-content";
    SEARCH in LEFT_LEAF "div.workspace-leaf-content" ["data-type" = "search"];
    SEARCH_RESULTS in SEARCH "div.search-result-container.mod-global-search.node-insert-event";
    SEARCH_FILE in SEARCH_RESULTS "div.tree-item.search-result";
    SEARCH_MATCHES in SEARCH_FILE "div.search-result-file-matches";
    SEARCH_MATCH in SEARCH_MATCHES "div.search-result-file-match.tappable";

    RIGHT_SPLIT in WORKSPACE "div.workspace-split.mod-horizontal.mod-sidedock.mod-right-split";

    ROOT_SPLIT in WORKSPACE "div.workspace-split.mod-vertical.mod-root";
    TABS in ROOT_SPLIT "div.workspace-tabs.mod-active.mod-top";
    TAB_BAR in TABS "div.workspace-tab-header-container";
    TAB_LIST in TAB_BAR "div.workspace-tab-header-container-inner";
    ACTIVE_TAB in TAB_LIST "div.workspace-tab-header.tappable.is-active.mod-active"
        ["data-type" = "markdown"];
    TAB_CONTENT in TABS "div.workspace-tab-container";
    LEAF in TAB_CONTENT "div.workspace-leaf.mod-active";
    ICON_BUTTON in LEAF "button.clickable-icon.view-action";
    NOTE in LEAF "div.workspace-leaf-content" ["data-type" = "markdown"];
    VIEW in NOTE "div.view-content";
    READING in VIEW "div.markdown-reading-view";
    PREVIEW in READING
        "div.markdown-preview-view.markdown-rendered.node-insert-event.is-readable-line-width";
    SIZER in PREVIEW "div.markdown-preview-sizer.markdown-preview-section";
    PROPERTIES in SIZER "div.metadata-container";
    PROPERTY in PROPERTIES "div.metadata-property";
    PROPERTY_KEY in PROPERTY "div.metadata-property-key";
    PROPERTY_NAME in PROPERTY_KEY "input.metadata-property-key-input" ["type" = "text"];
    PROPERTY_VALUE in PROPERTY "div.metadata-property-value";
    BLOCK in SIZER "div";
    H1 in BLOCK "h1";
    H2 in BLOCK "h2";
    H3 in BLOCK "h3";
    H4 in BLOCK "h4";
    H5 in BLOCK "h5";
    H6 in BLOCK "h6";
    TEXT in BLOCK "p";
    LINK in TEXT "a.internal-link" ["href" = "Note"];
    UNRESOLVED_LINK in TEXT "a.internal-link.is-unresolved" ["href" = "Missing"];
    TAG in TEXT "a.tag" ["href" = "#tag"];
    MARK in TEXT "mark";
    INLINE_CODE in TEXT "code";
    EMBED in TEXT "span.internal-embed.markdown-embed.inline-embed.is-loaded";
    TASKS in BLOCK "ul.contains-task-list";
    TASK in TASKS "li.task-list-item" ["data-task" = " "];
    CHECKBOX in TASK "input.task-list-item-checkbox" ["type" = "checkbox"];
    DONE_TASK in TASKS "li.task-list-item.is-checked" ["data-task" = "x"];
    CHECKED_CHECKBOX in DONE_TASK "input.task-list-item-checkbox" ["type" = "checkbox"];
    LIST in BLOCK "ul.has-list-bullet";
    LIST_ITEM in LIST "li";
    BULLET in LIST_ITEM "span.list-bullet";
    TABLE in BLOCK "table";
    TABLE_BODY in TABLE "tbody";
    TABLE_ROW in TABLE_BODY "tr";
    CODE_BLOCK in BLOCK "pre";
    CODE in CODE_BLOCK "code";
    NOTE_CALLOUT in BLOCK "div.callout" ["data-callout" = "note"];
    CALLOUT_TITLE in NOTE_CALLOUT "div.callout-title";
    CALLOUT_ICON in CALLOUT_TITLE "div.callout-icon";
    CALLOUT_SVG in CALLOUT_ICON "svg.svg-icon";
    ABSTRACT_CALLOUT in BLOCK "div.callout" ["data-callout" = "abstract"];
    INFO_CALLOUT in BLOCK "div.callout" ["data-callout" = "info"];
    TODO_CALLOUT in BLOCK "div.callout" ["data-callout" = "todo"];
    TIP_CALLOUT in BLOCK "div.callout" ["data-callout" = "tip"];
    SUCCESS_CALLOUT in BLOCK "div.callout" ["data-callout" = "success"];
    QUESTION_CALLOUT in BLOCK "div.callout" ["data-callout" = "question"];
    WARNING_CALLOUT in BLOCK "div.callout" ["data-callout" = "warning"];
    FAILURE_CALLOUT in BLOCK "div.callout" ["data-callout" = "failure"];
    DANGER_CALLOUT in BLOCK "div.callout" ["data-callout" = "danger"];
    BUG_CALLOUT in BLOCK "div.callout" ["data-callout" = "bug"];
    EXAMPLE_CALLOUT in BLOCK "div.callout" ["data-callout" = "example"];
    QUOTE_CALLOUT in BLOCK "div.callout" ["data-callout" = "quote"];

    GRAPH_LEAF in LEAF "div.workspace-leaf-content" ["data-type" = "graph"];
    GRAPH in GRAPH_LEAF "div.view-content";
    GRAPH_TEXT in GRAPH "div.graph-view.color-text";
    GRAPH_LINE in GRAPH "div.graph-view.color-line";
    GRAPH_NODE in GRAPH "div.graph-view.color-fill";
    GRAPH_UNRESOLVED in GRAPH "div.graph-view.color-fill-unresolved";
    GRAPH_FOCUSED in GRAPH "div.graph-view.color-fill-focused";
    GRAPH_TAG in GRAPH "div.graph-view.color-fill-tag";
    GRAPH_ATTACHMENT in GRAPH "div.graph-view.color-fill-attachment";

    STATUS_BAR in APP "div.status-bar";
    MENU in BODY "div.menu";
    MODAL_CONTAINER in BODY "div.modal-container.mod-dim";
    MODAL in MODAL_CONTAINER "div.modal";
    SETTINGS in MODAL_CONTAINER "div.modal.mod-settings.mod-sidebar-layout";
    SETTINGS_CONTENT in SETTINGS "div.modal-content.vertical-tabs-container";
    SETTINGS_TABS in SETTINGS_CONTENT "div.vertical-tab-header";
    SETTINGS_PAGE in SETTINGS_CONTENT "div.vertical-tab-content-container";
    SETTINGS_TAB in SETTINGS_PAGE "div.vertical-tab-content";
    SETTINGS_ITEMS in SETTINGS_TAB "div.setting-items";
    SETTING in SETTINGS_ITEMS "div.setting-item";
    SETTING_CONTROL in SETTING "div.setting-item-control";
    INPUT in SETTING_CONTROL "input" ["type" = "text"];
    TOGGLE in SETTING_CONTROL "div.checkbox-container";
    ENABLED_TOGGLE in SETTING_CONTROL "div.checkbox-container.is-enabled";
    PROMPT in MODAL_CONTAINER "div.prompt";
    SUGGESTIONS in PROMPT "div.prompt-results";
    SUGGESTION in SUGGESTIONS "div.suggestion-item.mod-complex";
    SELECTED_SUGGESTION in SUGGESTIONS "div.suggestion-item.mod-complex.is-selected";
}

impl Part {
    /// Every part, parents first.
    pub(super) fn all() -> impl Iterator<Item = Self> {
        (0..Self::COUNT).map(Self)
    }

    /// Whether only its icon counts, and so neither its colors nor the pointer.
    pub(super) fn is_only_for_icons(self) -> bool {
        (Self::ROWS.0..=Self::CLOSED_FOLDER_NAME.0).contains(&self.0)
    }

    pub(super) fn index(self) -> usize {
        self.0
    }

    pub(super) fn parent(self) -> Option<Self> {
        self.markup().parent
    }

    /// The part and everything around it, from the inside out.
    pub(super) fn with_ancestors(self) -> impl Iterator<Item = Self> {
        iter::successors(Some(self), |part| part.parent())
    }

    /// Whether a selector has a class or the tag of the part anywhere in it.
    pub(super) fn is_named_in(self, selector: &str) -> bool {
        let is_part = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
        let mut words = selector.split(|letter| !is_part(letter));
        words.any(|word| NAMES[self.0].contains(&word))
    }

    fn markup(self) -> &'static Markup {
        &MARKUP[self.0]
    }
}

/// What a callout is, when it is not a note.
#[derive(Clone, Copy)]
pub(super) struct CalloutElement<'a> {
    pub kind: &'a str,
    /// The class of the icon in its title.
    pub icon: &'a str,
}

/// A part on the page of one color scheme.
#[derive(Clone, Copy)]
pub(super) struct Element<'a> {
    pub part: Part,
    pub scheme: ColorScheme,
    /// What the options of the theme add to `body`.
    pub classes: &'a [String],
    /// Whether the pointer is on it, and so on everything around it.
    pub is_hovered: bool,
    pub callout: Option<CalloutElement<'a>>,
}

impl<'a> Element<'a> {
    fn classes(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        let is_body = self.part == Part::BODY;
        let added = if is_body { self.classes } else { &[] };
        let scheme = is_body.then_some(match self.scheme {
            ColorScheme::Light => "theme-light",
            ColorScheme::Dark => "theme-dark",
        });
        let own = NAMES[self.part.0][1..].iter().copied();
        let icon = self.callout.filter(|_| self.part == Part::CALLOUT_SVG);
        own.chain(scheme)
            .chain(added.iter().map(String::as_str))
            .chain(icon.map(|callout| callout.icon))
    }
}

/// The siblings are not known, so no part is the first or the last of its parent.
impl css::Element for Element<'_> {
    fn parent(&self) -> Option<Self> {
        let part = self.part.parent()?;
        Some(Self { part, ..*self })
    }

    fn previous_sibling(&self) -> Option<Self> {
        None
    }

    fn next_sibling(&self) -> Option<Self> {
        None
    }

    fn first_child(&self) -> Option<Self> {
        None
    }

    fn is(&self, other: &Self) -> bool {
        self.part == other.part
    }

    fn local_name(&self) -> &str {
        NAMES[self.part.0][0]
    }

    fn id(&self) -> Option<&str> {
        None
    }

    fn each_class(&self, visit: &mut dyn FnMut(&str)) {
        self.classes().for_each(visit);
    }

    fn has_class(&self, class: &str) -> bool {
        self.classes().any(|own| own == class)
    }

    fn each_attribute(&self, visit: &mut dyn FnMut(&str)) {
        if let Some((name, _)) = self.part.markup().attribute {
            visit(name);
        }
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        if let Some(callout) = self.callout
            && self.part == Part::NOTE_CALLOUT
            && name == "data-callout"
        {
            return Some(callout.kind);
        }
        let attribute = self.part.markup().attribute;
        attribute.filter(|(own, _)| *own == name).map(|(_, it)| it)
    }

    fn state(&self) -> ElementState {
        ElementState {
            checked: self.part == Part::CHECKED_CHECKBOX,
            hover: self.is_hovered,
            ..ElementState::default()
        }
    }

    fn is_empty(&self) -> bool {
        false
    }

    fn is_first_child(&self) -> bool {
        self.part == Part::ROOT
    }

    fn is_last_child(&self) -> bool {
        self.part == Part::ROOT
    }

    fn siblings_before(&self) -> usize {
        usize::from(self.part != Part::ROOT)
    }

    fn siblings_after(&self) -> usize {
        usize::from(self.part != Part::ROOT)
    }
}
