//! The one set of icons that the app, its plugins and its themes draw from: coolicons, whose files and
//! license are in `assets`. Only Pip is a drawing of our own.
//!
//! Next to those of Lucide, which Obsidian draws, the drawings of coolicons leave more of their frame
//! empty. So the files here have a frame of 22 units instead of 24, and of 16 for the chevrons, and
//! a stroke that is still a twelfth of it. At the same size both sets then look alike.

macro_rules! icons {
    ($($icon:ident $file:literal [$($lucide:literal),*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum IconName {
            $($icon,)*
        }

        impl IconName {
            pub const ALL: &'static [Self] = &[$(Self::$icon,)*];

            /// Where [`file`](Self::file) finds the icon.
            pub const fn path(self) -> &'static str {
                match self {
                    $(Self::$icon => concat!("icons/", $file, ".svg"),)*
                }
            }

            /// The name of its file, without the extension.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$icon => $file,)*
                }
            }

            /// An SVG with a size of 24 by 24 in `currentColor`.
            pub const fn svg(self) -> &'static str {
                match self {
                    $(Self::$icon => include_str!(concat!("../assets/", $file, ".svg")),)*
                }
            }

            /// What Lucide calls the icon that this one stands in for, now and in older versions.
            /// Plugins, themes and Obsidian name icons that way.
            pub const fn lucide_names(self) -> &'static [&'static str] {
                match self {
                    $(Self::$icon => &[$($lucide),*],)*
                }
            }

            /// The icon for a name of Lucide, with or without `lucide-` before it.
            pub fn from_lucide(name: &str) -> Option<Self> {
                match name.strip_prefix("lucide-").unwrap_or(name) {
                    $($($lucide => Some(Self::$icon),)*)*
                    _ => None,
                }
            }
        }
    };
}

icons! {
    ArrowDownUp "arrow-down-up" ["arrow-up-down"];
    ArrowLeft "arrow-left" ["arrow-left"];
    ArrowRight "arrow-right" ["arrow-right"];
    ArrowUpRight "arrow-up-right" ["move-up-right", "arrow-up-right"];
    Asterisk "asterisk" ["asterisk"];
    Atom "atom" ["atom"];
    Ban "circle-slash" ["ban"];
    Bell "bell" ["bell"];
    Blockquote "blockquote" ["text-quote"];
    Bold "bold" ["bold"];
    Book "book" ["book"];
    BookOpen "book-open" ["book-open"];
    Bookmark "bookmark" ["bookmark"];
    BookmarkFilled "bookmark-fill" ["bookmark-filled"];
    Box "box" ["box", "package"];
    Braces "braces" ["braces", "curly-braces"];
    Brain "brain" ["brain"];
    Briefcase "briefcase" ["briefcase"];
    Bug "bug" ["bug"];
    Bulb "bulb" ["lightbulb"];
    Calendar "calendar" ["calendar"];
    Camera "camera" ["camera"];
    Car "car" ["car"];
    CaretUpDown "caret-up-down" ["chevrons-up-down"];
    ChartBar "chart-bar-vertical" ["chart-column", "bar-chart-3"];
    ChartLine "chart-line" ["chart-line", "line-chart"];
    Chat "chat" ["message-square"];
    ChatConversation "chat-conversation" ["messages-square"];
    ChatQuote "chat-quote" ["message-square-quote"];
    Check "check" ["check"];
    CheckAll "check-all" ["check-check"];
    ChevronDown "chevron-down" ["chevron-down"];
    ChevronLeft "chevron-left" ["chevron-left"];
    ChevronRight "chevron-right" ["chevron-right"];
    ChevronUp "chevron-up" ["chevron-up"];
    Circle "circle" ["circle"];
    CircleCheck "circle-check" ["circle-check", "circle-check-big", "check-circle", "check-circle-2"];
    CircleChevronDown "circle-chevron-down" ["circle-chevron-down"];
    CircleClose "circle-close" ["circle-x", "x-circle"];
    CircleCloseFilled "circle-close-fill" ["circle-x-filled"];
    CircleHelp "circle-help" ["circle-question-mark", "help-circle"];
    CircleInfo "circle-info" ["info"];
    CircleUser "circle-user" ["circle-user-round", "circle-user", "user-circle"];
    CircleWarning "circle-warning" ["circle-alert", "alert-circle"];
    ClipboardList "clipboard-list" ["clipboard-list"];
    Clock "clock" ["clock"];
    Clock12 "clock-12" ["clock-12"];
    Clock4 "clock-4" ["clock-4"];
    Close "close" ["x"];
    Cloud "cloud" ["cloud"];
    CloudCheck "cloud-check" ["cloud-check"];
    CloudOff "cloud-off" ["cloud-off"];
    Code "code" ["code-xml", "code-2", "code"];
    CodeBlock "code-block" ["square-code"];
    Coffee "coffee" ["coffee"];
    Columns "columns" ["columns-2", "columns"];
    Command "command" ["command"];
    Copy "copy" ["copy"];
    Cursor "cursor" ["mouse-pointer"];
    Dashboard "dashboard" ["layout-dashboard"];
    Database "database" ["database"];
    Diamond "diamond" ["diamond"];
    Download "download" ["download"];
    DisclosureDown "disclosure-down" [];
    DisclosureRight "disclosure-right" [];
    Droplet "droplet" ["droplet"];
    Dumbbell "dumbbell" ["dumbbell"];
    Eraser "eraser" ["eraser"];
    Expand "expand" ["maximize-2"];
    ExternalLink "external-link" ["external-link"];
    Eye "eye" ["eye"];
    FaceSmile "face-smile" ["smile"];
    File "file" ["file"];
    FilePlus "file-plus" ["file-plus"];
    FileText "file-text" ["file-text"];
    Film "film" ["film"];
    Flag "flag" ["flag"];
    FlagTriangle "flag-triangle" ["flag-triangle-right"];
    Flame "flame" ["flame"];
    Folder "folder" ["folder"];
    FolderOpen "folder-open" ["folder-open"];
    FolderPlus "folder-plus" ["folder-plus"];
    Frame "frame" ["frame"];
    Function "function" ["sigma"];
    Gift "gift" ["gift"];
    Globe "globe" ["globe"];
    GraduationCap "graduation-cap" ["graduation-cap"];
    Grid "grid" ["layout-grid"];
    GripVertical "grip-vertical" ["grip-vertical"];
    Hand "hand" ["hand"];
    Hash "hash" ["hash"];
    Heading "heading" ["heading"];
    Headphones "headphones" ["headphones"];
    Heart "heart" ["heart"];
    Highlighter "highlighter" ["highlighter"];
    History "history" ["history"];
    House "house" ["house", "home"];
    Image "image" ["image"];
    Italic "italic" ["italic"];
    Kanban "kanban" ["square-kanban"];
    Key "key" ["key", "key-round"];
    Keyboard "keyboard" ["keyboard"];
    Laptop "laptop" ["laptop"];
    Layers "layers" ["layers"];
    LayoutTemplate "layout-template" ["layout-template"];
    Leaf "leaf" ["leaf"];
    Library "library" ["library"];
    Link "link" ["link"];
    ListChecklist "list-checklist" ["list-checks"];
    ListFilter "list-filter" ["list-filter"];
    ListOrdered "list-ordered" ["list-ordered"];
    ListTree "list-tree" ["list-tree"];
    ListUnordered "list-unordered" ["list"];
    Lock "lock" ["lock"];
    Mail "mail" ["mail"];
    Map "map" ["map"];
    Mention "mention" ["at-sign"];
    Minus "minus" ["minus", "slash"];
    Mobile "mobile" ["smartphone"];
    Monitor "monitor" ["monitor"];
    Moon "moon" ["moon"];
    MoreHorizontal "more-horizontal" ["ellipsis", "more-horizontal"];
    Mountain "mountain" ["mountain"];
    MusicNote "music-note" ["music-2"];
    Network "network" ["network"];
    Note "note" ["sticker"];
    OctagonWarning "octagon-warning" ["octagon-alert", "alert-octagon"];
    Palette "palette" ["palette"];
    PanelLeft "panel-left" ["panel-left"];
    PanelRight "panel-right" ["panel-right"];
    PaperPlane "paper-plane" ["send-horizontal"];
    Paperclip "paperclip" ["paperclip"];
    Paw "paw" ["paw-print"];
    Pause "pause" ["pause"];
    Pencil "pencil" ["pencil"];
    PencilLine "pencil-line" ["square-pen"];
    Phone "phone" ["phone"];
    Pin "pin" ["pin"];
    Pip "pip" [];
    Plane "plane" ["plane"];
    Play "play" ["play"];
    Plus "plus" ["plus"];
    Puzzle "puzzle" ["puzzle"];
    Quote "quote-right" ["quote", "quote-glyph"];
    Redo "redo" ["redo-2"];
    Reload "reload" ["refresh-cw"];
    Repeat "repeat" ["repeat"];
    Search "search" ["search"];
    Server "server" ["server"];
    Settings "settings" ["settings"];
    ShoppingCart "shopping-cart" ["shopping-cart"];
    Shuffle "shuffle" ["shuffle"];
    Skull "skull" ["skull"];
    Sliders "slider-3" ["sliders-horizontal"];
    Sparkles "sparkles" ["sparkles"];
    Spinner "spinner" ["loader"];
    Square "square" ["square"];
    SquareCheck "square-check" ["square-check", "square-check-big", "check-square"];
    Star "star" ["star"];
    Strikethrough "strikethrough" ["strikethrough"];
    Sun "sun" ["sun"];
    Sword "sword" ["swords"];
    Table "table" ["table-2", "table"];
    Tag "tag" ["tag"];
    Text "text" ["type"];
    TextAlignCenter "text-align-center" ["text-align-center", "align-center"];
    ThumbsDown "thumbs-down" ["thumbs-down"];
    ThumbsUp "thumbs-up" ["thumbs-up"];
    Timer "timer" ["timer"];
    Trash "trash" ["trash-2", "trash"];
    Tree "tree" ["tree-deciduous"];
    TriangleWarning "triangle-warning" ["triangle-alert", "alert-triangle"];
    Undo "undo" ["undo-2"];
    User "user" ["user-round", "user", "user-2"];
    UserCheck "user-check-corner" ["user-check"];
    UserClose "user-close-corner" ["user-x"];
    UserPlus "user-plus-corner" ["user-plus"];
    Users "users" ["users"];
    Utensils "utensils" ["utensils"];
    Variable "variable" ["square-sigma"];
    WavyHelp "wavy-help" ["badge-question-mark", "badge-help"];
    WavyInfo "wavy-info" ["badge-info"];
    Window "window" ["app-window"];
    Zap "zap" ["zap"];
}

/// The SVG at a [`path`](IconName::path).
pub fn file(path: &str) -> Option<&'static str> {
    let icon = IconName::ALL.iter().find(|icon| icon.path() == path);
    icon.map(|icon| icon.svg())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_fills_as_much_of_its_frame_as_those_of_lucide() {
        for icon in IconName::ALL {
            let frames = ["viewBox=\"1 1 22 22\"", "viewBox=\"4 4 16 16\""];
            let has_frame = frames.iter().any(|frame| icon.svg().contains(frame));
            assert!(has_frame, "{icon:?} still has the frame of coolicons");
            assert!(!icon.svg().contains("stroke-width=\"2\""), "{icon:?}");
        }
    }
}
