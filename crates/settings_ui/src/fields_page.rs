use std::{
    collections::{HashMap, HashSet},
    fmt::Display,
    rc::Rc,
    sync::Arc,
};

use css::{Color, Environment, FromCss};
use gpui::{
    AnyElement, AnyView, App, AppContext, BorrowAppContext, Context, Entity, Global, Hsla,
    IntoElement, ParentElement, Rems, Render, SharedString, Styled, Subscription, WeakEntity,
    Window, div,
};
use language::tr;
use markdown::ClockTime;
use settings::{
    AppearanceSettings, Choice, DatePattern, DeviceSettings, Exclusions, Field, FontFamily,
    FontSize, ImageStorage, Page, Stored, TabSize, VaultSettings,
};
use ui::{
    Button, ButtonVariant, ColorWell, EMOJI_FONT, Icon, IconName, IconSize, Label, PopUpButton,
    Slider, Stepper, Switch, THEME_FONT, ThemeContext, Tone, Tooltip, rems_from_px,
};

use crate::{
    DeviceConfig, Hotkeys, KnownVaults, SettingsRow, SettingsSection, SettingsStore, VaultConfig,
    active_vault, has_command,
    page_parts::{self, PartPlace},
    run_command,
    text_setting::{TextForm, TextSetting},
    theme_options::ThemeOptions,
};

/// The fields that the app acts on.
#[derive(Default)]
struct ProvidedFields(HashSet<Field>);

impl Global for ProvidedFields {}

/// Shows the controls of these settings. The app calls it for every setting that it acts on. The
/// others keep their value in the file and are on no page, because their control would do nothing.
pub fn provide_fields(fields: impl IntoIterator<Item = Field>, cx: &mut App) {
    cx.update_default_global(|provided: &mut ProvidedFields, _| provided.0.extend(fields));
}

type BuildControl = Rc<dyn Fn(&Entity<VaultConfig>, &mut Window, &mut App) -> AnyView>;

/// The controls that other crates make.
#[derive(Default)]
struct ProvidedControls(HashMap<Field, BuildControl>);

impl Global for ProvidedControls {}

/// Shows this control for a setting, for one that needs more than the settings know, such as the
/// templates of the vault. The page builds it each time that it comes up. It must not keep the
/// [`VaultConfig`], which would keep the vault open.
pub fn provide_control<V: Render>(
    field: Field,
    build: impl Fn(&Entity<VaultConfig>, &mut Window, &mut App) -> Entity<V> + 'static,
    cx: &mut App,
) {
    let build: BuildControl = Rc::new(move |config, window, cx| build(config, window, cx).into());
    cx.update_default_global(|provided: &mut ProvidedControls, _| {
        provided.0.insert(field, build);
    });
    provide_fields([field], cx);
}

/// Whether a field has a control now. The pages and search both ask this.
pub(crate) fn is_shown(field: Field, cx: &App) -> bool {
    let has_command = |id| has_command(id, cx);
    let is_provided = || {
        let provided = cx.try_global::<ProvidedFields>();
        provided.is_some_and(|provided| provided.0.contains(&field))
    };
    match field {
        Field::NativeWindowEffects if cfg!(target_os = "linux") => false,
        Field::CheckForUpdates | Field::UpdateChannel => {
            has_command(CHECK_FOR_UPDATES) && cx.has_global::<DeviceConfig>()
        }
        Field::Language => cx.has_global::<DeviceConfig>(),
        Field::NativeWindowEffects | Field::WorkspaceMode => {
            is_provided() && cx.has_global::<DeviceConfig>()
        }
        Field::LocalVaults => cx.has_global::<KnownVaults>(),
        Field::RemoteVaults => KnownVaults::has_sync(cx),
        Field::ImportFiles => has_command(IMPORT_FILES),
        Field::ImportApps => has_command(IMPORT_APP),
        Field::ExportNote => EXPORTS.iter().all(|(id, _)| has_command(id)),
        Field::ImageFolder => {
            let uses_folder = |config: Entity<VaultConfig>| {
                let settings = config.read(cx).settings.read(cx).get();
                settings.editor.image_storage == ImageStorage::Folder
            };
            is_provided() && active_vault(cx).is_some_and(uses_folder)
        }
        _ => is_provided(),
    }
}

const CHECK_FOR_UPDATES: &str = "app.check-updates";
const IMPORT_FILES: &str = "import.files";
const IMPORT_APP: &str = "import.app";
/// The commands that export the open note, with what each makes.
const EXPORTS: [(&str, &str); 3] = [
    ("export.active-pdf", "PDF"),
    ("export.active-html", "HTML"),
    ("export.active-csv", "CSV"),
];
/// The command that shows the themes of the marketplace, which the page of the theme offers.
pub const BROWSE_THEMES: &str = "marketplace.browse-themes";

/// A page that shows the fields of [`Page`] with a control for each.
pub(crate) struct FieldsPage {
    page: Page,
    config: WeakEntity<VaultConfig>,
    settings: Entity<SettingsStore<VaultSettings>>,
    texts: HashMap<Text, Entity<TextSetting>>,
    provided: HashMap<Field, AnyView>,
    fonts: Vec<FontFamily>,
    theme_options: Option<Entity<ThemeOptions>>,
    parts: Vec<(PartPlace, AnyView)>,
    /// Which of [`EXPORTS`] the button for the open note uses.
    export: usize,
    _subscriptions: Vec<Subscription>,
}

/// The settings that the user types.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Text {
    ExcludedFiles,
    AccentColor,
    ImageFolder,
    DailyNotesFolder,
    DailyNotesFormat,
    UntimedReminder,
    DigestTime,
    QuietHoursStart,
    QuietHoursEnd,
}

const MISSING_THEME: language::Text = tr!(
    "This theme is not on this computer, so the default look is in use. Install or import the \
     theme here, or choose another one"
);
const TIME_HINT: language::Text = tr!("Write a time such as 08:30");

impl Text {
    const ALL: [(Self, Page); 9] = [
        (Self::ExcludedFiles, Page::General),
        (Self::AccentColor, Page::Appearance),
        (Self::ImageFolder, Page::Editor),
        (Self::DailyNotesFolder, Page::ImportExport),
        (Self::DailyNotesFormat, Page::ImportExport),
        (Self::UntimedReminder, Page::Notifications),
        (Self::DigestTime, Page::Notifications),
        (Self::QuietHoursStart, Page::Notifications),
        (Self::QuietHoursEnd, Page::Notifications),
    ];

    fn label(self) -> language::Text {
        match self {
            Self::ExcludedFiles => Field::ExcludedFiles.info().label,
            Self::AccentColor => tr!("Accent color as a hex code"),
            Self::ImageFolder => Field::ImageFolder.info().label,
            Self::DailyNotesFolder => Field::DailyNotesFolder.info().label,
            Self::DailyNotesFormat => Field::DailyNotesFormat.info().label,
            Self::UntimedReminder => Field::UntimedReminder.info().label,
            Self::DigestTime => tr!("Digest time"),
            Self::QuietHoursStart => tr!("Start of quiet hours"),
            Self::QuietHoursEnd => tr!("End of quiet hours"),
        }
    }

    fn width(self) -> Rems {
        match self {
            Self::AccentColor => rems_from_px(92.),
            Self::ExcludedFiles
            | Self::ImageFolder
            | Self::DailyNotesFolder
            | Self::DailyNotesFormat => rems_from_px(200.),
            _ => rems_from_px(64.),
        }
    }

    fn form(self) -> TextForm {
        macro_rules! time {
            ($field:ident) => {
                TextForm {
                    show: |settings| settings.tasks.$field.to_string().into(),
                    set: |settings, text| assign(&mut settings.tasks.$field, time(text)),
                    hint: TIME_HINT,
                    placeholder: "",
                }
            };
        }
        match self {
            Self::ExcludedFiles => TextForm {
                show: |settings| settings.files.exclude_patterns.join(", ").into(),
                set: |settings, text| assign(&mut settings.files.exclude_patterns, patterns(text)),
                hint: tr!("Write folders and patterns such as drafts, *.tmp"),
                placeholder: "drafts, *.tmp",
            },
            Self::AccentColor => TextForm {
                show: |settings| {
                    let color = &settings.appearance.accent_color;
                    if *color == AppearanceSettings::default().accent_color {
                        SharedString::default()
                    } else {
                        color.to_string().into()
                    }
                },
                set: |settings, text| {
                    let color = if text.is_empty() {
                        Some(AppearanceSettings::default().accent_color)
                    } else {
                        opaque_color(text).map(|color| color.to_string().into())
                    };
                    assign(&mut settings.appearance.accent_color, color)
                },
                hint: tr!("Write a color such as #0a84ff"),
                placeholder: "#0a84ff",
            },
            Self::ImageFolder => TextForm {
                show: |settings| settings.editor.image_folder.to_string().into(),
                set: |settings, text| assign(&mut settings.editor.image_folder, folder(text)),
                hint: FOLDER_HINT,
                placeholder: "",
            },
            Self::DailyNotesFolder => TextForm {
                show: |settings| settings.daily_notes.folder.to_string().into(),
                set: |settings, text| assign(&mut settings.daily_notes.folder, folder(text)),
                hint: FOLDER_HINT,
                placeholder: "",
            },
            Self::DailyNotesFormat => TextForm {
                show: |settings| settings.daily_notes.format.as_str().to_owned().into(),
                set: |settings, text| {
                    assign(&mut settings.daily_notes.format, DatePattern::new(text))
                },
                hint: tr!("Write a pattern such as yyyy-MM-dd"),
                placeholder: "",
            },
            Self::UntimedReminder => time!(untimed_reminder),
            Self::DigestTime => time!(digest_time),
            Self::QuietHoursStart => time!(quiet_hours_start),
            Self::QuietHoursEnd => time!(quiet_hours_end),
        }
    }
}

const FOLDER_HINT: language::Text = tr!("Write a folder inside the vault, such as Notes/Daily");

fn assign<T>(setting: &mut T, value: Option<T>) -> bool {
    let is_valid = value.is_some();
    if let Some(value) = value {
        *setting = value;
    }
    is_valid
}

fn time(text: &str) -> Option<ClockTime> {
    ClockTime::read(&format!("{text:0>5}").into())
}

fn patterns(text: &str) -> Option<Vec<Arc<str>>> {
    let patterns = text.split(',').map(str::trim);
    let patterns: Vec<_> = patterns
        .filter(|pattern| !pattern.is_empty())
        .map(Arc::from)
        .collect();
    Exclusions::new(&patterns).map(|_| patterns)
}

/// A path in the vault, which cannot lead out of it.
fn folder(text: &str) -> Option<Arc<str>> {
    let path = text.trim_matches('/');
    let is_inside = path.is_empty() || vault::VaultPath::parse(path).is_ok();
    is_inside.then(|| path.into())
}

/// The mobile app reads only `#rrggbb`, so a color has to be one that this can write.
fn opaque_color(text: &str) -> Option<Color> {
    let environment = Environment {
        viewport_width: 0.,
        viewport_height: 0.,
        color_scheme: css::ColorScheme::Light,
        font_size: 16.,
    };
    let color = Color::from_css(text, &environment);
    color.filter(|color| color.alpha >= 1.)
}

const ACCENTS: [(language::Text, &str); 4] = [
    (tr!("Pink"), "#ef476f"),
    (tr!("Amber"), "#dda23b"),
    (tr!("Blue"), "#6f98bc"),
    (tr!("Lilac"), "#a98bc4"),
];
/// Stands for the accent of the theme while the user has another one.
const THEME_ACCENT: &str = "#87a878";
const SWATCH_SIZE: Rems = rems_from_px(20.);

impl FieldsPage {
    pub fn new(
        page: Page,
        config: &Entity<VaultConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = config.read(cx).settings.clone();
        let texts: HashMap<_, _> = Text::ALL
            .into_iter()
            .filter(|(_, place)| *place == page)
            .map(|(text, _)| {
                let setting = cx.new(|cx| {
                    let (label, width) = (text.label(), text.width());
                    TextSetting::new(&settings, label, width, text.form(), window, cx)
                });
                (text, setting)
            })
            .collect();
        let provided = cx.try_global::<ProvidedControls>();
        let provided: Vec<_> = provided.map_or_else(Vec::new, |provided| {
            let fields = page.fields();
            let controls =
                fields.filter_map(|field| Some((field, provided.0.get(&field)?.clone())));
            controls.collect()
        });
        let provided = provided
            .into_iter()
            .map(|(field, build)| (field, build(config, window, cx)))
            .collect();
        let mut subscriptions = vec![
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe(config, |_, _, cx| cx.notify()),
            cx.observe_global::<Hotkeys>(|_, cx| cx.notify()),
        ];
        subscriptions.extend(
            texts
                .values()
                .map(|text| cx.observe(text, |_, _, cx| cx.notify())),
        );
        if cx.has_global::<DeviceConfig>() {
            let device = DeviceConfig::store(cx).clone();
            subscriptions.push(cx.observe(&device, |_, _, cx| cx.notify()));
        }
        let fonts = if page == Page::Appearance {
            let names = cx.text_system().all_font_names().into_iter();
            // The system hides the fonts that start with a dot.
            let names = names.filter(|name| {
                let is_of_app = name.starts_with(THEME_FONT) || EMOJI_FONT == Some(name.as_str());
                !name.starts_with('.') && !is_of_app
            });
            std::iter::once(FontFamily::default())
                .chain(names.map(|name| FontFamily::named(&name)))
                .collect()
        } else {
            Vec::new()
        };
        let theme_options =
            (page == Page::Appearance).then(|| cx.new(|cx| ThemeOptions::new(config, cx)));
        let parts = page_parts::build(page, config, window, cx);
        Self {
            page,
            config: config.downgrade(),
            settings,
            texts,
            provided,
            fonts,
            theme_options,
            parts,
            export: 0,
            _subscriptions: subscriptions,
        }
    }

    /// What a control does with the value that the user chose.
    fn set<V: Clone + Send + Sync + 'static>(
        &self,
        assign: fn(&mut VaultSettings, V),
    ) -> impl Fn(V, &mut Window, &mut App) + 'static {
        let settings = self.settings.clone();
        move |value, _, cx| {
            settings.update(cx, |settings, cx| {
                settings.update(move |settings| assign(settings, value.clone()), cx);
            });
        }
    }

    fn text(&self, text: Text) -> AnyElement {
        let text = self.texts.get(&text).cloned();
        div().children(text).into_any_element()
    }

    fn problem(&self, field: Field, cx: &App) -> Option<SharedString> {
        let texts: &[Text] = match field {
            Field::ExcludedFiles => &[Text::ExcludedFiles],
            Field::AccentColor => &[Text::AccentColor],
            Field::ImageFolder => &[Text::ImageFolder],
            Field::DailyNotesFolder => &[Text::DailyNotesFolder],
            Field::DailyNotesFormat => &[Text::DailyNotesFormat],
            Field::UntimedReminder => &[Text::UntimedReminder],
            Field::DailyDigest => &[Text::DigestTime],
            Field::QuietHours => &[Text::QuietHoursStart, Text::QuietHoursEnd],
            _ => &[],
        };
        let mut texts = texts.iter().filter_map(|text| self.texts.get(text));
        texts.find_map(|text| text.read(cx).problem())
    }

    fn controls(&self, field: Field, cx: &Context<Self>) -> Vec<AnyElement> {
        if let Some(control) = self.provided.get(&field) {
            return vec![control.clone().into_any_element()];
        }
        let settings = self.settings.read(cx).get();
        let VaultSettings {
            appearance,
            editor,
            files,
            tasks,
            ..
        } = settings;
        let switch = |is_on: bool, assign: fn(&mut VaultSettings, bool)| {
            let info = field.info();
            Switch::new(info.id, info.label, is_on)
                .hide_label()
                .on_toggle(self.set(assign))
                .into_any_element()
        };
        let control = match field {
            Field::OpenLastVault => switch(settings.general.auto_open_last_vault, |all, value| {
                all.general.auto_open_last_vault = value;
            }),
            Field::ExcludedFiles => self.text(Text::ExcludedFiles),
            Field::HiddenFiles => switch(!files.hide_hidden_files, |all, value| {
                all.files.hide_hidden_files = !value;
            }),
            Field::CheckForUpdates => {
                let is_on = DeviceConfig::get(cx).updates.auto_check;
                device_switch(field, is_on, |all, is_on| all.updates.auto_check = is_on)
            }
            Field::Language => {
                let language = DeviceConfig::get(cx).general.language;
                choice(field, language, |language, _, cx| {
                    let device = DeviceConfig::store(cx).clone();
                    device.update(cx, |device, cx| {
                        device.update(move |all| all.general.language = language, cx);
                    });
                })
            }
            Field::UpdateChannel => {
                let channel = DeviceConfig::get(cx).updates.channel;
                choice(field, channel, |channel, _, cx| {
                    let device = DeviceConfig::store(cx).clone();
                    device.update(cx, |device, cx| {
                        device.update(move |all| all.updates.channel = channel, cx);
                    });
                })
            }
            Field::NativeWindowEffects => {
                let is_on = DeviceConfig::get(cx).appearance.native_window_effects;
                device_switch(field, is_on, |all, is_on| {
                    all.appearance.native_window_effects = is_on;
                })
            }
            Field::WorkspaceMode => {
                let mode = DeviceConfig::get(cx).appearance.workspace_mode;
                choice(field, mode, |mode, _, cx| {
                    let device = DeviceConfig::store(cx).clone();
                    device.update(cx, |device, cx| {
                        device.update(move |all| all.appearance.workspace_mode = mode, cx);
                    });
                })
            }
            Field::SidebarViewMenu => switch(appearance.sidebar_view_menu, |all, value| {
                all.appearance.sidebar_view_menu = value;
            }),
            Field::Theme => {
                let browse = has_command(BROWSE_THEMES, cx)
                    .then(|| command_button(BROWSE_THEMES, tr!("Browse Themes")));
                return browse
                    .into_iter()
                    .chain([self.theme(appearance, cx)])
                    .collect();
            }
            Field::ColorScheme => choice(
                field,
                appearance.color_scheme,
                self.set(|all, scheme| all.appearance.color_scheme = scheme),
            ),
            Field::AccentColor => {
                return vec![self.accent(appearance, cx), self.text(Text::AccentColor)];
            }
            Field::InterfaceFont => self.font(field, &appearance.ui_font_family, |all, font| {
                all.appearance.ui_font_family = font;
            }),
            Field::EditorFont => self.font(field, &appearance.editor_font_family, |all, font| {
                all.appearance.editor_font_family = font;
            }),
            Field::HeadingFont => self.font(field, &appearance.heading_font_family, |all, font| {
                all.appearance.heading_font_family = font;
            }),
            Field::InterfaceFontSize => self.size(field, appearance.ui_font_size, |all, size| {
                all.appearance.ui_font_size = FontSize::clamped(size);
            }),
            Field::EditorFontSize => self.size(field, appearance.editor_font_size, |all, size| {
                all.appearance.editor_font_size = FontSize::clamped(size);
            }),
            Field::TabSize => {
                let info = field.info();
                let range = TabSize::MIN..=TabSize::MAX;
                let stepper = Stepper::new(info.id, info.label, editor.tab_size.get(), range)
                    .on_change(self.set(|all, size| {
                        all.editor.tab_size = TabSize::clamped(size);
                    }));
                return vec![value(editor.tab_size.get()), stepper.into_any_element()];
            }
            Field::UseSpaces => switch(editor.use_spaces, |all, value| {
                all.editor.use_spaces = value;
            }),
            Field::TextWidth => choice(
                field,
                editor.text_width,
                self.set(|all, width| all.editor.text_width = width),
            ),
            Field::WordWrap => switch(editor.word_wrap, |all, value| {
                all.editor.word_wrap = value;
            }),
            Field::Folding => switch(editor.folding, |all, value| all.editor.folding = value),
            Field::LineNumbers => switch(editor.show_line_numbers, |all, value| {
                all.editor.show_line_numbers = value;
            }),
            Field::SlashCommands => switch(editor.slash_commands, |all, value| {
                all.editor.slash_commands = value;
            }),
            Field::FormattingToolbar => switch(editor.markdown_toolbar, |all, value| {
                all.editor.markdown_toolbar = value;
            }),
            Field::VimMode => switch(editor.vim_mode, |all, value| all.editor.vim_mode = value),
            Field::ImageStorage => choice(
                field,
                editor.image_storage,
                self.set(|all, storage| all.editor.image_storage = storage),
            ),
            Field::ImageFolder => self.text(Text::ImageFolder),
            Field::DailyNotesFolder => self.text(Text::DailyNotesFolder),
            Field::DailyNotesFormat => self.text(Text::DailyNotesFormat),
            Field::TeamTemplates => switch(settings.templates.show_team, |all, value| {
                all.templates.show_team = value;
            }),
            Field::TaskReminders => switch(tasks.reminders, |all, value| {
                all.tasks.reminders = value;
            }),
            Field::DefaultReminder => choice(
                field,
                tasks.default_reminder,
                self.set(|all, reminder| all.tasks.default_reminder = reminder),
            ),
            Field::UntimedReminder => self.text(Text::UntimedReminder),
            Field::DailyDigest => {
                let is_on = switch(tasks.digest, |all, value| all.tasks.digest = value);
                return vec![self.text(Text::DigestTime), is_on];
            }
            Field::Mentions => switch(tasks.mentions, |all, value| all.tasks.mentions = value),
            Field::QuietHours => {
                let is_on = switch(tasks.quiet_hours, |all, value| {
                    all.tasks.quiet_hours = value;
                });
                return vec![
                    self.text(Text::QuietHoursStart),
                    Label::new(tr!("to")).tone(Tone::Muted).into_any_element(),
                    self.text(Text::QuietHoursEnd),
                    is_on,
                ];
            }
            Field::NotificationSound => switch(tasks.sound, |all, value| all.tasks.sound = value),
            Field::ImportFiles => command_button(IMPORT_FILES, tr!("Choose…")),
            Field::ImportApps => command_button(IMPORT_APP, tr!("Import…")),
            Field::ExportNote => return self.export(cx),
            Field::LocalVaults
            | Field::RemoteVaults
            | Field::NotificationPermission
            | Field::DailyNotesTemplate
            | Field::AllowCommunityPlugins
            | Field::CorePlugins
            | Field::CommunityPlugins => return Vec::new(),
        };
        vec![control]
    }

    fn export(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let this = cx.weak_entity();
        let formats = EXPORTS.map(|(_, format)| format);
        let formats = PopUpButton::new("export-format", tr!("Format"), formats, self.export)
            .on_select(move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.export = index;
                    cx.notify();
                })
                .ok();
            });
        let (command, _) = EXPORTS[self.export];
        vec![
            formats.into_any_element(),
            command_button(command, tr!("Export…")),
        ]
    }

    fn has_theme(&self, name: &str, cx: &App) -> bool {
        *name == *AppearanceSettings::default().theme
            || self.config.upgrade().is_none_or(|config| {
                let mut themes = config.read(cx).themes().iter();
                themes.any(|theme| *theme.manifest.name == *name)
            })
    }

    fn theme(&self, appearance: &AppearanceSettings, cx: &App) -> AnyElement {
        let default = AppearanceSettings::default().theme;
        let mut names = vec![default];
        let mut labels = vec![SharedString::from(tr!("Default"))];
        if let Some(config) = self.config.upgrade() {
            for theme in config.read(cx).themes() {
                names.push(theme.manifest.name.clone());
                labels.push(theme.manifest.display_name.to_string().into());
            }
        }
        if !names.contains(&appearance.theme) {
            names.push(appearance.theme.clone());
            labels.push(tr!("{theme} (not installed)", theme = appearance.theme).into());
        }
        let selected = names.iter().position(|name| *name == appearance.theme);
        let set = self.set(|all, name| all.appearance.theme = name);
        let info = Field::Theme.info();
        PopUpButton::new(info.id, info.label, labels, selected.unwrap_or_default())
            .on_select(move |index, window, cx| {
                if let Some(name) = names.get(index) {
                    set(name.clone(), window, cx);
                }
            })
            .into_any_element()
    }

    fn accent(&self, appearance: &AppearanceSettings, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let default = AppearanceSettings::default().accent_color;
        let current = &appearance.accent_color;
        let own = if *current == default {
            theme.colors.accent
        } else {
            swatch_color(THEME_ACCENT).unwrap_or(theme.colors.accent)
        };
        let mut colors = vec![(tr!("Accent of the theme"), default, own)];
        colors.extend(
            ACCENTS.iter().filter_map(|(label, color)| {
                Some((*label, Arc::from(*color), swatch_color(color)?))
            }),
        );
        let is_known = colors
            .iter()
            .any(|(_, color, _)| color.eq_ignore_ascii_case(current));
        let ring = theme.colors.text;
        let circle = |color: Hsla, is_chosen: bool| {
            div()
                .size(SWATCH_SIZE)
                .p(rems_from_px(2.))
                .rounded_full()
                .border_1()
                .border_color(if is_chosen { ring } else { ring.alpha(0.) })
                .child(div().size_full().rounded_full().bg(color))
        };
        let swatches = colors
            .into_iter()
            .enumerate()
            .map(|(index, (label, value, color))| {
                let is_chosen = value.eq_ignore_ascii_case(current);
                let set = self.set(|all, color| all.appearance.accent_color = color);
                let circle = circle(color, is_chosen);
                let button = Button::content(("accent", index), label, circle)
                    .variant(ButtonVariant::Ghost)
                    .tooltip(Tooltip::new(label))
                    .on_click(move |_, window, cx| set(value.clone(), window, cx));
                div().flex_none().child(button)
            });
        let custom = opaque_color(current).filter(|_| !is_known);
        let settings = self.settings.downgrade();
        let start = Color {
            alpha: 1.,
            ..custom.unwrap_or(theme.source().tokens.semantic.accent.default)
        };
        let well = ColorWell::new("custom-accent", tr!("Custom color"), Some(start))
            .face(match custom {
                Some(color) => circle(ui::hsla(color), true).into_any_element(),
                None => Icon::new(IconName::Palette)
                    .size(IconSize::Small)
                    .into_any_element(),
            })
            .on_change(move |color, cx| {
                let color: Arc<str> = color.to_string().into();
                settings
                    .update(cx, |settings, cx| {
                        settings.update(move |all| all.appearance.accent_color = color.clone(), cx);
                    })
                    .ok();
            });
        div()
            .flex()
            .items_center()
            .children(swatches)
            .child(well)
            .into_any_element()
    }

    fn font(
        &self,
        field: Field,
        current: &FontFamily,
        assign: fn(&mut VaultSettings, FontFamily),
    ) -> AnyElement {
        let mut fonts = self.fonts.clone();
        // It can be a font of another device.
        if !fonts.contains(current) {
            fonts.push(current.clone());
        }
        let labels: Vec<_> = fonts
            .iter()
            .map(|font| match font.name() {
                None if field == Field::HeadingFont => tr!("Same as the text").into(),
                _ => SharedString::from(font.label().to_owned()),
            })
            .collect();
        let selected = fonts.iter().position(|font| font == current);
        let set = self.set(assign);
        let info = field.info();
        PopUpButton::new(info.id, info.label, labels, selected.unwrap_or_default())
            .on_select(move |index, window, cx| {
                if let Some(font) = fonts.get(index) {
                    set(font.clone(), window, cx);
                }
            })
            .into_any_element()
    }

    fn size(
        &self,
        field: Field,
        size: FontSize,
        assign: fn(&mut VaultSettings, f64),
    ) -> AnyElement {
        let info = field.info();
        let slider = Slider::new(
            info.id,
            info.label,
            size.get(),
            FontSize::MIN..=FontSize::MAX,
        )
        .step(1.)
        .on_change(self.set(assign));
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(div().w(rems_from_px(160.)).child(slider))
            .child(
                div()
                    .w(rems_from_px(40.))
                    .child(value(format!("{} px", size.get()))),
            )
            .into_any_element()
    }
}

fn swatch_color(text: &str) -> Option<Hsla> {
    opaque_color(text).map(ui::hsla)
}

fn value(value: impl Display) -> AnyElement {
    Label::new(value.to_string())
        .tone(Tone::Secondary)
        .into_any_element()
}

/// Turns a setting of this computer on and off.
fn device_switch(field: Field, is_on: bool, assign: fn(&mut DeviceSettings, bool)) -> AnyElement {
    let info = field.info();
    Switch::new(info.id, info.label, is_on)
        .hide_label()
        .on_toggle(move |is_on, _, cx| {
            let device = DeviceConfig::store(cx).clone();
            device.update(cx, |device, cx| {
                device.update(move |all| assign(all, is_on), cx);
            });
        })
        .into_any_element()
}

fn choice<C: Choice>(
    field: Field,
    current: C,
    set: impl Fn(C, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let info = field.info();
    let labels = C::ALL.iter().map(|choice| choice.label());
    let selected = C::ALL.iter().position(|choice| *choice == current);
    PopUpButton::new(info.id, info.label, labels, selected.unwrap_or_default())
        .on_select(move |index, window, cx| {
            if let Some(choice) = C::ALL.get(index) {
                set(*choice, window, cx);
            }
        })
        .into_any_element()
}

/// Runs a command of the app, in the window of the vault and not in this one.
fn command_button(id: &'static str, label: language::Text) -> AnyElement {
    Button::new(id, label)
        .variant(ButtonVariant::Secondary)
        .on_click(move |_, _, cx| run_command(id, cx))
        .into_any_element()
}

impl Render for FieldsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut sections: Vec<(language::Text, Vec<SettingsRow>)> = Vec::new();
        for field in self.page.fields().filter(|field| is_shown(*field, cx)) {
            let row = SettingsRow::field(field)
                .problem(self.problem(field, cx))
                .children(self.controls(field, cx));
            let row = match &self.settings.read(cx).get().appearance.theme {
                theme if field == Field::Theme && !self.has_theme(theme, cx) => {
                    row.description(MISSING_THEME)
                }
                _ => row,
            };
            let section = field.info().section;
            match sections.last_mut() {
                Some((title, rows)) if *title == section => rows.push(row),
                _ => sections.push((section, vec![row])),
            }
        }
        let theme = Field::Theme.info().section;
        let part = |wanted: PartPlace| {
            let parts = self.parts.iter().filter(move |(place, _)| *place == wanted);
            parts.map(|(_, view)| view.clone())
        };
        let sections = sections.into_iter().map(|(title, rows)| {
            let options = self.theme_options.clone().filter(|_| title == theme);
            let section = SettingsSection::new(title)
                .children(part(PartPlace::Rows(title)))
                .children(rows);
            div().pb(rems_from_px(20.)).child(section).children(options)
        });
        div()
            .flex()
            .flex_col()
            .children(part(PartPlace::Start))
            .children(sections)
            .children(part(PartPlace::End))
    }
}
