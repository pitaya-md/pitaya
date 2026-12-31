use gpui::{Action, AnyWindowHandle, App, Entity, Global, Subscription, WeakEntity};

use crate::{Hotkeys, VaultConfig};

/// The vault of the window that the user worked in last.
#[derive(Default)]
struct ActiveVault {
    config: Option<WeakEntity<VaultConfig>>,
    window: Option<AnyWindowHandle>,
    _subscriptions: Vec<Subscription>,
}

impl Global for ActiveVault {}

/// The configuration that the settings window shows. It does not keep the vault open.
pub fn active_vault(cx: &App) -> Option<Entity<VaultConfig>> {
    let active = cx.try_global::<ActiveVault>()?;
    active.config.as_ref()?.upgrade()
}

/// Shows the settings of this vault in the settings window and gives the app its shortcuts. Call it
/// when a window of a vault becomes active, with that window. A window without a vault gives
/// `None`. The settings window itself is not one of them.
pub fn set_active_vault(vault: Option<(&Entity<VaultConfig>, AnyWindowHandle)>, cx: &mut App) {
    let Some((config, window)) = vault else {
        if active_vault(cx).is_some() {
            forget(cx);
        }
        return;
    };
    if active_vault(cx).as_ref() == Some(config) {
        cx.global_mut::<ActiveVault>().window = Some(window);
        return;
    }
    let hotkeys = config.read(cx).hotkeys.clone();
    Hotkeys::apply(&hotkeys.read(cx).get().clone(), cx);
    let subscriptions = vec![
        cx.observe(&hotkeys, |hotkeys, cx| {
            Hotkeys::apply(&hotkeys.read(cx).get().clone(), cx);
        }),
        cx.observe_release(config, |_, cx| forget(cx)),
    ];
    cx.set_global(ActiveVault {
        config: Some(config.downgrade()),
        window: Some(window),
        _subscriptions: subscriptions,
    });
}

/// Runs an action in the window of the active vault, and brings that window to the front.
pub fn run_in_vault_window(action: Box<dyn Action>, cx: &mut App) {
    let window = cx
        .try_global::<ActiveVault>()
        .and_then(|vault| vault.window);
    let Some(window) = window else {
        return;
    };
    let run = window.update(cx, |_, window, cx| {
        window.activate_window();
        window.dispatch_action(action, cx);
    });
    if let Err(error) = run {
        log::warn!("the window of the vault is gone: {error:#}");
    }
}

/// Runs a command of the app by its id, in the window of the active vault.
pub fn run_command(id: &str, cx: &mut App) {
    let mut commands = Hotkeys::commands(cx).iter();
    let command = commands.find(|command| *command.hotkey().id == *id);
    if let Some(action) = command.map(|command| command.action.boxed_clone()) {
        run_in_vault_window(action, cx);
    }
}

pub fn has_command(id: &str, cx: &App) -> bool {
    let mut commands = Hotkeys::commands(cx).iter();
    commands.any(|command| *command.hotkey().id == *id)
}

fn forget(cx: &mut App) {
    Hotkeys::apply(&settings::Overrides::default(), cx);
    cx.set_global(ActiveVault::default());
}

/// Calls `on_change` when another vault becomes the active one.
pub(crate) fn observe_active_vault(
    cx: &mut App,
    on_change: impl FnMut(&mut App) + 'static,
) -> Subscription {
    if !cx.has_global::<ActiveVault>() {
        cx.set_global(ActiveVault::default());
    }
    cx.observe_global::<ActiveVault>(on_change)
}
