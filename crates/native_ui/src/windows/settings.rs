use async_channel::Sender;
use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::{AccessibilitySettings, UISettings};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::core::Result;

use crate::{Material, Settings};

/// The first build that lets a window choose its backdrop, Windows 11 22H2.
const FIRST_BUILD_WITH_BACKDROPS: u32 = 22621;

pub(crate) fn settings() -> Settings {
    let settings = UISettings::new();
    let is_enabled = |read: fn(&UISettings) -> Result<bool>| {
        settings
            .as_ref()
            .is_ok_and(|settings| read(settings).unwrap_or(true))
    };
    let shows_mica = build_number() >= FIRST_BUILD_WITH_BACKDROPS
        && is_enabled(UISettings::AdvancedEffectsEnabled);
    Settings {
        material: if shows_mica {
            Material::Mica
        } else {
            Material::Opaque
        },
        reduce_motion: !is_enabled(UISettings::AnimationsEnabled),
        increase_contrast: AccessibilitySettings::new()
            .and_then(|settings| settings.HighContrast())
            .unwrap_or(false),
        ..Settings::default()
    }
}

fn build_number() -> u32 {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `version` is a live structure of the size it says it has.
    match unsafe { RtlGetVersion(&mut version) }.ok() {
        Ok(()) => version.dwBuildNumber,
        Err(error) => {
            log::error!("could not read the version of Windows: {error}");
            0
        }
    }
}

/// Windows stops reporting changes once the settings are dropped.
pub(crate) struct Observer {
    _settings: Option<UISettings>,
}

pub(crate) fn observe(changes: Sender<()>) -> Observer {
    let settings = watch(changes)
        .inspect_err(|error| log::error!("could not follow the system's settings: {error}"))
        .ok();
    Observer {
        _settings: settings,
    }
}

fn watch(changes: Sender<()>) -> Result<UISettings> {
    let settings = UISettings::new()?;
    settings.AdvancedEffectsEnabledChanged(&TypedEventHandler::new({
        let changes = changes.clone();
        move |_, _| {
            changes.try_send(()).ok();
            Ok(())
        }
    }))?;
    settings.ColorValuesChanged(&TypedEventHandler::new({
        let changes = changes.clone();
        move |_, _| {
            changes.try_send(()).ok();
            Ok(())
        }
    }))?;
    settings.AnimationsEnabledChanged(&TypedEventHandler::new(move |_, _| {
        changes.try_send(()).ok();
        Ok(())
    }))?;
    Ok(settings)
}
