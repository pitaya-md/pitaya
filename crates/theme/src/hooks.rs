mod tree;

use css::{Gradient, Longhand, Value};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

pub(crate) use tree::Tree;

macro_rules! hooks {
    ($($hook:ident $name:literal $(in $parent:ident)? $tag:literal
        $(.$class:literal)* $([$attribute:literal = $value:literal])*;)*) => {
        /// The elements that community themes may style, as documented in "Stable Hooks and
        /// Selectors", in the markup that the documented selectors expect.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Hook {
            $($hook,)*
        }

        impl Hook {
            pub const ALL: &'static [Self] = &[$(Self::$hook,)*];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$hook => $name,)*
                }
            }

            const fn markup(self) -> Markup {
                match self {
                    $(Self::$hook => Markup {
                        parent: hooks!(@parent $($parent)?),
                        tag: $tag,
                        classes: &[$($class,)*],
                        attributes: &[$(($attribute, $value),)*],
                    },)*
                }
            }
        }
    };
    (@parent) => { None };
    (@parent $parent:ident) => { Some(Self::$parent) };
}

impl Hook {
    pub(crate) const fn parent(self) -> Option<Self> {
        self.markup().parent
    }

    /// Whether a gradient can be drawn on the hook. The boxes of a note are drawn one paragraph after
    /// the other, so theirs have to go along the lines, and a stretch of text has only one color.
    pub fn shows_gradient(self, gradient: &Gradient) -> bool {
        match self {
            Self::Blockquote | Self::Callout | Self::CodeBlock => {
                gradient.angle.rem_euclid(180.) == 90.
            }
            Self::Link
            | Self::Strong
            | Self::Emphasis
            | Self::Strikethrough
            | Self::Highlight
            | Self::InlineCode
            | Self::MarkdownTag
            | Self::EditorTag
            | Self::Paragraph
            | Self::CodeBlockCode
            | Self::CalloutTitle
            | Self::UnorderedList
            | Self::UnorderedListItem
            | Self::OrderedList
            | Self::OrderedListItem
            | Self::TaskCheckbox
            | Self::CheckedTaskCheckbox
            | Self::Rule
            | Self::Table
            | Self::TableHead
            | Self::TableHeadRow
            | Self::TableHeadCell
            | Self::TableBody
            | Self::TableRow
            | Self::TableCell => false,
            _ => true,
        }
    }
}

struct Markup {
    parent: Option<Hook>,
    tag: &'static str,
    classes: &'static [&'static str],
    attributes: &'static [(&'static str, &'static str)],
}

hooks! {
    Root "root" "html";
    Body "body" in Root "body";

    AppShell "app-shell" in Body "div" ."app-shell";
    AppTitlebar "app-titlebar" in AppShell "div" ."app-titlebar";
    AppContent "app-content" in AppShell "div" ."app-content";
    AppSidebar "app-sidebar" in AppContent "aside" ."app-sidebar";
    AppRibbon "app-ribbon" in AppSidebar "div" ."app-ribbon";
    FileTreeItem "file-tree-item" in AppSidebar "button" ."file-tree-item"
        ["data-kind" = "file"] ["role" = "treeitem"] ["aria-selected" = "false"];
    ActiveFileTreeItem "file-tree-item-active" in AppSidebar "button" ."file-tree-item" ."active"
        ["data-kind" = "file"] ["role" = "treeitem"] ["aria-selected" = "true"];
    FileTreeFolder "file-tree-folder" in AppSidebar "button" ."file-tree-item"
        ["data-kind" = "folder"] ["role" = "treeitem"] ["aria-selected" = "false"];
    AppRightSidebar "app-right-sidebar" in AppContent "aside" ."app-right-sidebar";
    AppMain "app-main" in AppContent "main" ."app-main";
    TabBar "tab-bar" in AppMain "div" ."tab-bar" ["role" = "tablist"];
    TabTrigger "tab-trigger" in TabBar "button" ."tab-trigger"
        ["role" = "tab"] ["data-state" = "inactive"] ["aria-selected" = "false"];
    ActiveTabTrigger "tab-trigger-active" in TabBar "button" ."tab-trigger"
        ["role" = "tab"] ["data-state" = "active"] ["aria-selected" = "true"];
    StatusbarItem "statusbar-item" in AppShell "button" ."statusbar-item";
    NoteHeaderTitle "note-header-title" in AppMain "input" ."note-header-title";
    NotePropertiesCard "note-properties-card" in AppMain "div" ."note-properties-card";
    NotePropertyName "note-property-name" in NotePropertiesCard "span" ."note-property-name";
    NotePropertyValue "note-property-value" in NotePropertiesCard "span" ."note-property-value";
    NotePropertyTagChip "note-property-tag-chip" in NotePropertiesCard "span"
        ."note-property-tag-chip";

    MarkdownSurface "markdown-surface" in AppMain "div" ."markdown-surface";
    ReadingViewContent "reading-view-content" in MarkdownSurface "div" ."reading-view-content";
    Heading1 "h1" in ReadingViewContent "h1";
    Heading2 "h2" in ReadingViewContent "h2";
    Heading3 "h3" in ReadingViewContent "h3";
    Heading4 "h4" in ReadingViewContent "h4";
    Heading5 "h5" in ReadingViewContent "h5";
    Heading6 "h6" in ReadingViewContent "h6";
    Paragraph "p" in ReadingViewContent "p";
    Link "a" in Paragraph "a" ["href" = ""];
    Strong "strong" in Paragraph "strong";
    Emphasis "em" in Paragraph "em";
    Strikethrough "del" in Paragraph "del";
    Highlight "mark" in Paragraph "mark";
    InlineCode "code" in Paragraph "code";
    MarkdownTag "markdown-tag" in Paragraph "span" ."markdown-tag";
    EditorTag "cm-tag" in Paragraph "span" ."cm-tag";
    Image "img" in Paragraph "img";
    NoteEmbed "note-embed" in Paragraph "span" ."note-embed";
    CodeBlock "pre" in ReadingViewContent "pre";
    CodeBlockCode "pre-code" in CodeBlock "code";
    Blockquote "blockquote" in ReadingViewContent "blockquote";
    Callout "callout" in ReadingViewContent "div" ."callout";
    CalloutTitle "callout-title" in Callout "div" ."callout-title";
    UnorderedList "ul" in ReadingViewContent "ul";
    UnorderedListItem "ul-li" in UnorderedList "li";
    TaskCheckbox "task-checkbox" in UnorderedListItem "span" ."task-checkbox"
        ["role" = "checkbox"] ["data-state" = "unchecked"];
    CheckedTaskCheckbox "task-checkbox-checked" in UnorderedListItem "span" ."task-checkbox"
        ["role" = "checkbox"] ["data-state" = "checked"];
    OrderedList "ol" in ReadingViewContent "ol";
    OrderedListItem "ol-li" in OrderedList "li";
    Rule "hr" in ReadingViewContent "hr";
    Table "table" in ReadingViewContent "table";
    TableHead "thead" in Table "thead";
    TableHeadRow "thead-tr" in TableHead "tr";
    TableHeadCell "th" in TableHeadRow "th";
    TableBody "tbody" in Table "tbody";
    TableRow "tbody-tr" in TableBody "tr";
    TableCell "td" in TableRow "td";

    DefaultButton "button-default" in Body "button"
        ["data-slot" = "button"] ["data-variant" = "default"];
    SecondaryButton "button-secondary" in Body "button"
        ["data-slot" = "button"] ["data-variant" = "secondary"];
    OutlineButton "button-outline" in Body "button"
        ["data-slot" = "button"] ["data-variant" = "outline"];
    GhostButton "button-ghost" in Body "button"
        ["data-slot" = "button"] ["data-variant" = "ghost"];
    DestructiveButton "button-destructive" in Body "button"
        ["data-slot" = "button"] ["data-variant" = "destructive"];

    IconButton "icon-button" in Body "button" ."icon-button";
    Input "input" in Body "input" ["data-slot" = "input"];
    Switch "switch" in Body "button"
        ["data-slot" = "switch"] ["role" = "switch"] ["data-state" = "unchecked"];
    CheckedSwitch "switch-checked" in Body "button"
        ["data-slot" = "switch"] ["role" = "switch"] ["data-state" = "checked"];
    SwitchThumb "switch-thumb" in Switch "span" ["data-slot" = "switch-thumb"];
    SliderTrack "slider-track" in Body "span" ["data-slot" = "slider-track"];
    SliderRange "slider-range" in SliderTrack "span" ["data-slot" = "slider-range"];
    SliderThumb "slider-thumb" in Body "span" ["data-slot" = "slider-thumb"];

    SettingsWindow "settings-window" in Body "div" ."settings-window";
    SettingsSidebar "settings-sidebar" in SettingsWindow "aside" ."settings-sidebar";
    SettingsSection "settings-section" in SettingsWindow "div" ."settings-section";
    SearchResult "search-result" in Body "div" ."search-result"
        ["role" = "option"] ["aria-selected" = "false"];
    SelectedSearchResult "search-result-selected" in Body "div" ."search-result"
        ["role" = "option"] ["aria-selected" = "true"];

    PopupSurface "popup-surface" in Body "div" ["data-popup-surface" = ""];
    CommandSurface "command-surface" in Body "div"
        ["data-slot" = "dialog-content"] ["data-command-surface" = ""];
    CommandItem "command-item" in CommandSurface "div" ["data-slot" = "command-item"]
        ["role" = "option"] ["aria-selected" = "false"];
    SelectedCommandItem "command-item-selected" in CommandSurface "div"
        ["data-slot" = "command-item"] ["role" = "option"] ["aria-selected" = "true"];
    Dialog "dialog-content" in Body "div" ["data-slot" = "dialog-content"] ["role" = "dialog"];
    AlertDialog "alert-dialog-content" in Body "div"
        ["data-slot" = "alert-dialog-content"] ["role" = "alertdialog"];
    DropdownMenu "dropdown-menu-content" in Body "div"
        ["data-slot" = "dropdown-menu-content"] ["data-popup-surface" = ""] ["role" = "menu"];
    ContextMenu "context-menu-content" in Body "div"
        ["data-slot" = "context-menu-content"] ["role" = "menu"];
    Select "select-content" in Body "div" ["data-slot" = "select-content"];
    Popover "popover-content" in Body "div"
        ["data-slot" = "popover-content"] ["data-popup-surface" = ""];
    HoverCard "hover-card-content" in Body "div" ["data-slot" = "hover-card-content"];
}

impl Hook {
    /// Whether macOS and Windows draw this themselves. Themes only style it on other systems.
    pub const fn is_system_surface(self) -> bool {
        matches!(
            self,
            Self::AlertDialog | Self::DropdownMenu | Self::ContextMenu | Self::Select
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HookState {
    Rest,
    Hover,
    Focus,
    /// Pressed, which implies hovered.
    Active,
}

impl HookState {
    pub const ALL: [Self; 4] = [Self::Rest, Self::Hover, Self::Focus, Self::Active];

    /// The state of everything around a hook in this state.
    pub(crate) const fn of_ancestors(self) -> Self {
        match self {
            Self::Rest | Self::Focus => Self::Rest,
            Self::Hover => Self::Hover,
            Self::Active => Self::Active,
        }
    }
}

/// What a theme sets on a hook beyond the tokens, in property order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties(Vec<(Longhand, Value)>);

/// Each state holds all properties of the hook in that state, or `None` when it looks as at rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct HookStyle {
    pub(crate) rest: Properties,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) hover: Option<Properties>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) focus: Option<Properties>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) active: Option<Properties>,
}

/// The hooks that a theme styles. Built-in themes style none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HookStyles(Vec<(Hook, HookStyle)>);

impl Properties {
    pub fn get(&self, longhand: Longhand) -> Option<&Value> {
        self.iter()
            .find(|(set, _)| *set == longhand)
            .map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Longhand, &Value)> {
        self.0.iter().map(|(longhand, value)| (*longhand, value))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<(Longhand, Value)> for Properties {
    fn from_iter<I: IntoIterator<Item = (Longhand, Value)>>(properties: I) -> Self {
        Self(properties.into_iter().collect())
    }
}

impl HookStyle {
    /// The properties while the pointer is on the hook, if they are different then.
    pub fn hover(&self) -> Option<&Properties> {
        self.hover.as_ref()
    }

    pub fn properties(&self, state: HookState) -> &Properties {
        let state = match state {
            HookState::Rest => None,
            HookState::Hover => self.hover.as_ref(),
            HookState::Focus => self.focus.as_ref(),
            HookState::Active => self.active.as_ref(),
        };
        state.unwrap_or(&self.rest)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rest.is_empty()
            && self.hover.is_none()
            && self.focus.is_none()
            && self.active.is_none()
    }
}

impl HookStyles {
    /// Leaves it to the app how large the text of the hook is.
    pub fn forget_text_size(&mut self, hook: Hook) {
        for (_, style) in self.0.iter_mut().filter(|(styled, _)| *styled == hook) {
            let is_size = |longhand| matches!(longhand, Longhand::FontSize | Longhand::LineHeight);
            style.rest.0.retain(|(longhand, _)| !is_size(*longhand));
        }
    }

    pub fn get(&self, hook: Hook) -> Option<&HookStyle> {
        self.iter()
            .find(|(styled, _)| *styled == hook)
            .map(|(_, style)| style)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Hook, &HookStyle)> {
        self.0.iter().map(|(hook, style)| (*hook, style))
    }
}

impl FromIterator<(Hook, HookStyle)> for HookStyles {
    fn from_iter<I: IntoIterator<Item = (Hook, HookStyle)>>(styles: I) -> Self {
        Self(styles.into_iter().collect())
    }
}

impl Serialize for Properties {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (longhand, value) in self.iter() {
            map.serialize_entry(longhand.name(), &value.to_string())?;
        }
        map.end()
    }
}

impl Serialize for HookStyles {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (hook, style) in self.iter() {
            map.serialize_entry(hook.name(), style)?;
        }
        map.end()
    }
}
