use std::sync::Arc;

use markdown::ClockTime;
use serde_json::{Map, Value};

use crate::{
    Error, Result,
    file::{SettingsFile, VaultFile, read_key, write_key},
    value::{
        AppLanguage, ColorScheme, DatePattern, DefaultReminder, FontFamily, FontSize, ImageStorage,
        LineHeight, SaveInterval, Stored, TabSize, TextWidth, UpdateChannel, WorkspaceMode,
    },
};

macro_rules! settings_file {
    (
        $(#[$file_meta:meta])*
        $file:ident {
            $($section:ident $section_name:literal $section_type:ident {
                $($(#[$key_meta:meta])* $key:ident $key_name:literal: $type:ty = $default:expr;)*
            })*
        }
    ) => {
        $(#[$file_meta])*
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $file {
            $(pub $section: $section_type,)*
        }

        $(
            #[derive(Clone, Debug, PartialEq)]
            pub struct $section_type {
                $($(#[$key_meta])* pub $key: $type,)*
            }

            impl Default for $section_type {
                fn default() -> Self {
                    Self {
                        $($key: $default,)*
                    }
                }
            }
        )*

        impl $file {
            /// Every key of the file, as `section.key`.
            pub const KEYS: &'static [&'static str] =
                &[$($(concat!($section_name, ".", $key_name),)*)*];

            /// Every setting in the shape of the file, also those that have their default.
            pub fn to_stored(&self) -> Map<String, Value> {
                let mut stored = Map::new();
                $($(write_key(&mut stored, $section_name, $key_name, &self.$section.$key);)*)*
                stored
            }

            /// Takes changes in the shape of the file. A setting that does not exist, or a value
            /// that it cannot have, is an error.
            pub fn read_changes(changes: &Map<String, Value>) -> Result<impl Fn(&mut Self) + use<>> {
                let changed = changes.iter().flat_map(|(section, values)| {
                    let values = values.as_object().into_iter().flatten();
                    values.map(move |(key, value)| (section.as_str(), key.as_str(), value))
                });
                let mut read: Vec<Box<dyn Fn(&mut Self)>> = Vec::new();
                for (section, key, value) in changed {
                    match (section, key) {
                        $($(($section_name, $key_name) => {
                            let value = <$type as Stored>::read(value)
                                .ok_or_else(|| Error::invalid_setting(section, key))?;
                            read.push(Box::new(move |file| file.$section.$key = value.clone()));
                        })*)*
                        _ => return Err(Error::invalid_setting(section, key)),
                    }
                }
                Ok(move |file: &mut Self| read.iter().for_each(|change| change(file)))
            }
        }

        impl SettingsFile for $file {
            fn read(stored: &Map<String, Value>) -> Self {
                let default = Self::default();
                Self {
                    $($section: $section_type {
                        $($key: read_key(stored, $section_name, $key_name)
                            .unwrap_or(default.$section.$key),)*
                    },)*
                }
            }

            fn write_changes(&self, before: &Self, stored: &mut Map<String, Value>) {
                $($(
                    if self.$section.$key != before.$section.$key {
                        write_key(stored, $section_name, $key_name, &self.$section.$key);
                    }
                )*)*
            }
        }
    };
}

settings_file! {
    /// `.pitaya/app.json`: what belongs to the vault and follows it to every device.
    VaultSettings {
        general "general" GeneralSettings {
            auto_open_last_vault "autoOpenLastVault": bool = true;
        }
        appearance "appearance" AppearanceSettings {
            /// The `name` of a theme, or `default` for the built-in one.
            theme "theme": Arc<str> = "default".into();
            /// What the user chose for the options of each theme, by the `name` of the theme.
            theme_options "themeOptions": Map<String, Value> = Map::new();
            color_scheme "colorscheme": ColorScheme = ColorScheme::default();
            /// A CSS color. The default leaves the accent to the theme.
            accent_color "accentColor": Arc<str> = "#fb7185".into();
            ui_font_family "uiFontFamily": FontFamily = FontFamily::default();
            ui_font_size "uiFontSize": FontSize = FontSize::clamped(13.);
            /// A menu for the views of the sidebar, in the place of a button for each.
            sidebar_view_menu "sidebarViewMenu": bool = false;
            editor_font_family "editorFontFamily": FontFamily = FontFamily::default();
            /// The headings have the font of the text without one.
            heading_font_family "headingFontFamily": FontFamily = FontFamily::default();
            editor_font_size "editorFontSize": FontSize = FontSize::clamped(16.);
            line_height "lineHeight": LineHeight = LineHeight::clamped(1.57);
        }
        editor "editor" EditorSettings {
            tab_size "tabSize": TabSize = TabSize::clamped(2.);
            use_spaces "useSpaces": bool = true;
            text_width "textWidth": TextWidth = TextWidth::default();
            word_wrap "wordWrap": bool = true;
            folding "folding": bool = true;
            show_line_numbers "showLineNumbers": bool = false;
            vim_mode "vimMode": bool = false;
            slash_commands "slashCommands": bool = true;
            markdown_toolbar "markdownToolbar": bool = false;
            auto_save "autoSave": bool = true;
            auto_save_interval "autoSaveInterval": SaveInterval = SaveInterval::clamped(2000.);
            image_storage "imageStorageLocation": ImageStorage = ImageStorage::default();
            /// A folder of the vault, for [`ImageStorage::Folder`].
            image_folder "imageStorageCustomPath": Arc<str> = "".into();
        }
        files "files" FilesSettings {
            exclude_patterns "excludePatterns": Vec<Arc<str>> =
                ["node_modules", ".git", "dist"].map(Arc::from).to_vec();
            hide_hidden_files "hideHiddenFiles": bool = true;
        }
        daily_notes "dailyNotes" DailyNotesSettings {
            folder "folder": Arc<str> = "Daily".into();
            format "format": DatePattern = DatePattern::default();
            /// The id of a template, or empty for none.
            template "templateId": Arc<str> = "".into();
        }
        templates "templates" TemplatesSettings {
            show_team "showTeam": bool = true;
            editor_hint_dismissed "editorHintDismissed": bool = false;
        }
        tasks "tasks" TasksSettings {
            reminders "remindersEnabled": bool = true;
            default_reminder "defaultReminder": DefaultReminder = DefaultReminder::default();
            /// When a task without a time reminds on its day.
            untimed_reminder "untimedReminderTime": ClockTime = const { clock_time(9, 0) };
            digest "digestEnabled": bool = true;
            digest_time "digestTime": ClockTime = const { clock_time(8, 30) };
            mentions "mentionsEnabled": bool = true;
            quiet_hours "quietHoursEnabled": bool = true;
            quiet_hours_start "quietHoursStart": ClockTime = const { clock_time(22, 0) };
            quiet_hours_end "quietHoursEnd": ClockTime = const { clock_time(7, 0) };
            sound "sound": bool = false;
        }
    }
}

settings_file! {
    /// `settings.json` in the app's own folder: what belongs to this device, whatever vault is open.
    DeviceSettings {
        general "general" DeviceGeneral {
            language "language": AppLanguage = AppLanguage::default();
        }
        appearance "appearance" DeviceAppearance {
            native_window_effects "nativeWindowEffects": bool = true;
            workspace_mode "workspaceMode": WorkspaceMode = WorkspaceMode::default();
        }
        plugins "plugins" PluginsSettings {
            allow_community "allowCommunity": bool = false;
        }
        updates "updates" UpdatesSettings {
            auto_check "autoCheck": bool = true;
            channel "channel": UpdateChannel = UpdateChannel::default();
            install_on_quit "installOnQuit": bool = true;
        }
    }
}

impl TasksSettings {
    /// Whether messages wait at this time of the day.
    pub fn is_quiet_at(&self, time: ClockTime) -> bool {
        let (start, end) = (self.quiet_hours_start, self.quiet_hours_end);
        self.quiet_hours
            && if start <= end {
                (start..end).contains(&time)
            } else {
                time >= start || time < end
            }
    }
}

impl VaultFile for VaultSettings {
    const NAME: &str = "app.json";
}

const fn clock_time(hour: u8, minute: u8) -> ClockTime {
    match ClockTime::new(hour, minute) {
        Some(time) => time,
        None => panic!("not a time"),
    }
}
