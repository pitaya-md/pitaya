//! Shared GPUI components styled from the active Pitaya theme.

mod actions;
mod active_theme;
mod button;
mod camera;
mod card;
mod choice_pills;
mod color_panel;
mod color_well;
mod control;
mod control_style;
mod dialog_buttons;
mod emoji_font;
mod file_manager;
mod hook_style;
mod icon;
mod keybinding_hint;
mod label;
mod late_items;
mod length;
mod list_row;
mod menu;
mod modal;
mod password_field;
mod pop_up_button;
mod popup;
mod progress;
mod prompt;
mod scrollbar;
mod segmented_control;
mod separator;
mod slider;
mod spoken;
mod spring;
mod stepper;
mod tab;
mod tab_motion;
mod text_field;
mod theme_assets;
mod theme_pictures;
mod toast;
mod toast_stack;
mod toggle;
mod tooltip;
mod tree;
mod tree_icon;
mod tree_motion;
mod tree_pile;
mod tree_selection;
mod tree_slides;
mod visible;
mod window_frame;

language::translations!();

/// Who the app is to the system. A package for Linux names its desktop entry after it, so that windows
/// get the icon of the app.
pub const APP_ID: &str = "app.pitaya.desktop";

/// The id of an app that stands next to an installed Pitaya. Without it the app has `APP_ID`.
pub struct AppId(pub &'static str);

impl gpui::Global for AppId {}

pub fn app_id(cx: &gpui::App) -> &'static str {
    cx.try_global::<AppId>().map_or(APP_ID, |id| id.0)
}

pub use actions::{
    Cancel, Collapse, Confirm, Expand, ExtendToFirst, ExtendToLast, ExtendToNext, ExtendToPrevious,
    FocusNext, FocusPrevious, KeepTyped, SelectFirst, SelectLast, SelectNext, SelectPrevious,
    ShowContextMenu, TypeOrConfirm,
};
pub use active_theme::{
    ActiveTheme, Colors, FontChoice, Fonts, InstalledFonts, Metrics, ThemeContext, ThemeFont,
    observe_theme, set_theme,
};
pub use button::{Button, ButtonVariant, CELL_PADDING};
pub use camera::{Camera, ZOOM_STEP};
pub use card::Card;
pub use choice_pills::{ChoicePill, ChoicePills};
pub use color_panel::pick_color;
pub use color_well::ColorWell;
pub use control::ControlSize;
pub use control_style::ControlStyle;
pub use dialog_buttons::{dialog_buttons, dialog_footer};
pub use emoji_font::EMOJI_FONT;
pub use file_manager::{REVEAL_LABEL, SHOW_FILE_LABEL};
pub use hook_style::{
    HookRefinement, UnsupportedStyle, gradient_fill, hsla, line_height, text_refinement, underline,
};
pub use icon::{Assets, Icon, IconName, IconShape, IconSize, draws_emoji};
pub use keybinding_hint::KeybindingHint;
pub use label::{Label, LabelSize, Tone};
pub use late_items::{AddItems, LateItems};
pub use length::{rems_from_px, set_rem_size};
pub use list_row::{IconTile, ListRow, ListRowKind};
pub use menu::{Menu, MenuItem};
pub use modal::{ModalKind, ModalLayer, command_height, dialog_radius};
pub use native_ui::{Alert, AlertButton, ButtonRole, copy_secret, show_alert};
pub use password_field::PasswordField;
pub use pop_up_button::PopUpButton;
pub use popup::{Align, ContextMenu, FloatingMenu, MENU_INSET, Popover, menu_surface};
pub use progress::{ProgressBar, Spinner};
pub use scrollbar::Scrollbar;
pub use segmented_control::SegmentedControl;
pub use separator::Separator;
pub use slider::Slider;
pub use spoken::spoken;
pub use spring::{Spring, spring};
pub use stepper::Stepper;
pub use tab::{Tab, TabBar};
pub use tab_motion::{RaisedTab, RaisedTabs};
pub use text_field::{FindChips, TextField, TextFieldEvent};
pub use theme_assets::{THEME_FONT, ThemeAssets, ThemeFontFamily, theme_icon, use_theme_assets};
pub use theme_pictures::{has_picture, has_picture_behind_notes, theme_picture};
pub use toast::{Toast, ToastId, ToastKind, ToastLayer};
pub use toggle::{Checkbox, RadioButton, Switch};
pub use tooltip::Tooltip;
pub use tree::{DraggedNode, Tree, TreeEvent, TreeNode};
pub use tree_icon::{TreeArrow, TreeIcon};
pub use visible::{css_color, readable_on};
pub use window_frame::{
    WindowSide, title_bar_area, traffic_lights, window_buttons, window_buttons_width, window_edges,
    window_frame,
};

use gpui::App;

/// Binds the keys of the components and shows the built-in theme for the system's scheme. Call it
/// once, before the first window opens.
pub fn init(cx: &mut App) {
    native_ui::init(cx);
    editor::bind_default_keys(cx);
    actions::bind_keys(cx);
    actions::register_focus_navigation(cx);
    popup::init(cx);
    prompt::init(cx);
    emoji_font::load(cx);
    active_theme::init(cx);
}
