use gpui::{App, Global, Task};

use crate::{Material, platform};

/// What the user chose in the system's settings, and what the system can show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub material: Material,
    pub reduce_motion: bool,
    pub increase_contrast: bool,
    pub sidebar_size: SidebarSize,
}

/// How large the rows of sidebars are, which macOS lets the user choose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SidebarSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            material: Material::Opaque,
            reduce_motion: false,
            increase_contrast: false,
            sidebar_size: SidebarSize::Medium,
        }
    }
}

/// A global that is replaced when the user changes something, for
/// [`observe_global`](gpui::App::observe_global).
pub struct SystemSettings {
    settings: Settings,
    /// Whether the user of the app wants materials where the system has them.
    allows_material: bool,
    _changes: Task<()>,
}

impl Global for SystemSettings {}

/// Reads the system's settings and follows them for as long as the app runs. This also drives
/// [`App::reduce_motion`].
pub fn init(cx: &mut App) {
    let (sender, changes) = async_channel::bounded(1);
    let observer = platform::observe(sender);
    let settings = platform::settings();
    let task = cx.spawn(async move |cx| {
        let _observer = observer;
        while changes.recv().await.is_ok() {
            cx.update(|cx| apply(platform::settings(), cx));
        }
    });
    cx.set_reduce_motion(settings.reduce_motion);
    cx.set_global(SystemSettings {
        settings,
        allows_material: true,
        _changes: task,
    });
}

fn apply(new: Settings, cx: &mut App) {
    cx.set_reduce_motion(new.reduce_motion);
    if cx.global::<SystemSettings>().settings != new {
        cx.global_mut::<SystemSettings>().settings = new;
    }
}

/// Lets windows show the materials of the system, or makes them opaque. Open windows follow. Call it
/// after [`init`].
pub fn allow_material(is_allowed: bool, cx: &mut App) {
    let current = cx.try_global::<SystemSettings>();
    if current.is_some_and(|system| system.allows_material != is_allowed) {
        cx.global_mut::<SystemSettings>().allows_material = is_allowed;
    }
}

/// What the system says now, without a material when the app does not allow one. The defaults until
/// [`init`] has run.
pub fn settings(cx: &App) -> Settings {
    cx.try_global::<SystemSettings>()
        .map_or_else(Settings::default, |system| Settings {
            material: if system.allows_material {
                system.settings.material
            } else {
                Material::Opaque
            },
            ..system.settings
        })
}
