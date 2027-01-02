//! The platform of the system with a tap. GPUI tells a platform what every window has in it, for screen
//! readers, so the showcase finds a button by its name and moves the pointer there like a person. It
//! also sees what the person at the computer does, who can end the showcase at any time.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

use futures::channel::oneshot;
use gpui::{accesskit::TreeUpdate, private::serde_json, *};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle as RawWindow,
};
use smallvec::SmallVec;

/// The person moved the mouse, and not only touched it.
const NUDGE: f32 = 24.;
const TRAIL: usize = 32;

/// What the showcase and its window share.
#[derive(Default)]
pub struct Stage {
    /// What the latest frame has, with its bounds in pixels of the screen.
    pub tree: RefCell<Option<TreeUpdate>>,
    /// Where the showcase put the pointer, the latest last. Linux tells of it a little later.
    trail: RefCell<VecDeque<Point<Pixels>>>,
    pub is_stopped: Cell<bool>,
    /// When the latest frame was handed to the system.
    pub drawn: Cell<Option<Instant>>,
    /// What the next dialog for a folder answers, instead of showing.
    pub folder: RefCell<Option<PathBuf>>,
    size: Size<Pixels>,
}

impl Stage {
    pub fn new(size: Size<Pixels>) -> Self {
        Self {
            size,
            ..Self::default()
        }
    }

    pub fn keep_pointer(&self, position: Point<Pixels>) {
        let mut trail = self.trail.borrow_mut();
        trail.push_back(position);
        if trail.len() > TRAIL {
            trail.pop_front();
        }
    }

    /// Whether the input is an echo of the showcase, which the window does not need again.
    fn judge(&self, input: &PlatformInput) -> bool {
        if self.is_stopped.get() {
            return false;
        }
        let trail = self.trail.borrow();
        if trail.is_empty() {
            return false;
        }
        match input {
            PlatformInput::MouseMove(moved) => {
                let is_far = trail.iter().all(|known| {
                    let away = moved.position - *known;
                    away.x.abs().max(away.y.abs()) > px(NUDGE)
                });
                self.is_stopped.set(is_far);
                !is_far
            }
            PlatformInput::KeyDown(key) if key.keystroke.key == "escape" => {
                self.is_stopped.set(true);
                true
            }
            PlatformInput::MouseExited(_) => true,
            PlatformInput::MouseDown(_) | PlatformInput::Scroll(_) => {
                self.is_stopped.set(true);
                false
            }
            _ => false,
        }
    }
}

macro_rules! forward {
    ($($(#[$attribute:meta])* fn $name:ident(&self $(, $given:ident: $kind:ty)*) $(-> $answer:ty)?;)*) => {
        $($(#[$attribute])* fn $name(&self $(, $given: $kind)*) $(-> $answer)? {
            self.system.$name($($given),*)
        })*
    };
}

macro_rules! forward_mut {
    ($(fn $name:ident(&mut self $(, $given:ident: $kind:ty)*) $(-> $answer:ty)?;)*) => {
        $(fn $name(&mut self $(, $given: $kind)*) $(-> $answer)? {
            self.system.$name($($given),*)
        })*
    };
}

pub struct TappedPlatform {
    pub system: Rc<dyn Platform>,
    pub stage: Rc<Stage>,
}

impl Platform for TappedPlatform {
    fn open_window(
        &self,
        handle: AnyWindowHandle,
        mut options: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        let middle = options.bounds.center();
        options.bounds = Bounds::centered_at(middle, self.stage.size);
        let system = self.system.open_window(handle, options)?;
        let stage = self.stage.clone();
        Ok(Box::new(TappedWindow { system, stage }))
    }

    fn prompt_for_paths(
        &self,
        options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        let Some(folder) = self.stage.folder.take() else {
            return self.system.prompt_for_paths(options);
        };
        let (sender, receiver) = oneshot::channel();
        if sender.send(Ok(Some(vec![folder]))).is_err() {
            log::warn!("nobody waits for the folder");
        }
        receiver
    }

    forward! {
        fn platform_info(&self) -> PlatformInfo;
        fn background_executor(&self) -> BackgroundExecutor;
        fn foreground_executor(&self) -> ForegroundExecutor;
        fn text_system(&self) -> Arc<dyn PlatformTextSystem>;
        fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>);
        fn quit(&self);
        fn set_initial_windowing(&self, request: WindowingRequest);
        fn request_windowing(&self, request: WindowingRequest) -> Task<anyhow::Result<()>>;
        fn restart(&self, binary_path: Option<PathBuf>, arguments: Vec<OsString>);
        fn activate(&self, ignoring_other_apps: bool);
        fn set_activation_policy(&self, policy: ActivationPolicy);
        fn hide(&self);
        fn hide_other_apps(&self);
        fn unhide_other_apps(&self);
        fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>>;
        fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>>;
        fn on_displays_changed(&self, callback: Box<dyn FnMut()>);
        fn active_window(&self) -> Option<AnyWindowHandle>;
        fn window_stack(&self) -> Option<Vec<AnyWindowHandle>>;
        fn window_appearance(&self) -> WindowAppearance;
        fn set_window_appearance(&self, appearance: Option<WindowAppearance>);
        fn button_layout(&self) -> Option<WindowButtonLayout>;
        fn text_scale_factor(&self) -> f32;
        fn on_text_scale_factor_change(&self, callback: Box<dyn FnMut()>);
        fn open_url(&self, url: &str);
        fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>);
        fn register_url_scheme(&self, url: &str) -> Task<Result<()>>;
        fn prompt_for_new_path(&self, directory: &Path, suggested_name: Option<&str>) -> oneshot::Receiver<Result<Option<PathBuf>>>;
        fn can_select_mixed_files_and_dirs(&self) -> bool;
        fn reveal_path(&self, path: &Path);
        fn open_with_system(&self, path: &Path);
        fn on_quit(&self, callback: Box<dyn FnMut() -> bool>);
        fn on_reopen(&self, callback: Box<dyn FnMut()>);
        fn on_system_sleep(&self, callback: Box<dyn FnMut()>);
        fn on_system_wake(&self, callback: Box<dyn FnMut()>);
        fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>);
        fn on_memory_warning(&self, callback: Box<dyn FnMut()>);
        fn gestures(&self) -> Option<Rc<dyn PlatformGestures>>;
        fn set_menus(&self, menus: Vec<Menu>, keymap: &Keymap);
        fn get_menus(&self) -> Option<Vec<OwnedMenu>>;
        fn set_dock_menu(&self, menu: Vec<MenuItem>, keymap: &Keymap);
        fn perform_dock_menu_action(&self, action: usize);
        fn add_recent_document(&self, path: &Path);
        fn update_jump_list(&self, menus: Vec<MenuItem>, entries: Vec<SmallVec<[PathBuf; 2]>>) -> Task<Vec<SmallVec<[PathBuf; 2]>>>;
        fn on_app_menu_action(&self, callback: Box<dyn FnMut(&dyn Action)>);
        fn on_will_open_app_menu(&self, callback: Box<dyn FnMut()>);
        fn on_validate_app_menu_command(&self, callback: Box<dyn FnMut(&dyn Action) -> bool>);
        fn debug_state(&self) -> serde_json::Value;
        fn thermal_state(&self) -> ThermalState;
        fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>);
        fn prevent_idle_sleep(&self, reason: &str) -> Task<Result<ActivityGuard>>;
        fn power_mode(&self) -> PowerMode;
        fn on_power_mode_change(&self, callback: Box<dyn FnMut()>);
        fn set_app_identity(&self, identifier: &str, name: &str);
        fn show_system_notification(&self, notification: SystemNotification);
        fn dismiss_system_notification(&self, tag: &str) -> Task<()>;
        fn on_system_notification_response(&self, callback: Box<dyn FnMut(SystemNotificationResponse)>);
        fn compositor_name(&self) -> &'static str;
        fn graphical_environment(&self) -> Option<GraphicalEnvironment>;
        fn app_path(&self) -> Result<PathBuf>;
        fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf>;
        fn set_cursor_style(&self, style: CursorStyle);
        fn hide_cursor_until_mouse_moves(&self);
        fn is_cursor_visible(&self) -> bool;
        fn should_auto_hide_scrollbars(&self) -> bool;
        fn read_from_clipboard(&self) -> Option<ClipboardItem>;
        fn write_to_clipboard(&self, item: ClipboardItem);
        fn read_from_clipboard_async(&self) -> Task<Result<Option<ClipboardItem>, ClipboardReadError>>;
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        fn read_from_primary(&self) -> Option<ClipboardItem>;
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        fn write_to_primary(&self, item: ClipboardItem);
        #[cfg(target_os = "macos")]
        fn read_from_find_pasteboard(&self) -> Option<ClipboardItem>;
        #[cfg(target_os = "macos")]
        fn write_to_find_pasteboard(&self, item: ClipboardItem);
        fn write_credentials(&self, url: &str, username: &str, password: &[u8]) -> Task<Result<()>>;
        #[cfg(target_os = "macos")]
        fn write_credentials_if_not_exists(&self, url: &str, username: &str, password: &[u8]) -> Task<Result<bool>>;
        fn read_credentials(&self, url: &str) -> Task<Result<Option<(String, Vec<u8>)>>>;
        fn delete_credentials(&self, url: &str) -> Task<Result<()>>;
        fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout>;
        fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper>;
        fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>);
    }
}

struct TappedWindow {
    system: Box<dyn PlatformWindow>,
    stage: Rc<Stage>,
}

impl HasWindowHandle for TappedWindow {
    fn window_handle(&self) -> Result<RawWindow<'_>, HandleError> {
        self.system.window_handle()
    }
}

impl HasDisplayHandle for TappedWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.system.display_handle()
    }
}

impl PlatformWindow for TappedWindow {
    fn on_input(&self, mut callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        let stage = self.stage.clone();
        self.system
            .on_input(Box::new(move |input| match stage.judge(&input) {
                true => DispatchEventResult::default(),
                false => callback(input),
            }));
    }

    fn a11y_init(&self, callbacks: A11yCallbacks) {
        (callbacks.activation)();
    }

    fn a11y_tree_update(&self, tree: TreeUpdate) {
        self.stage.tree.replace(Some(tree));
    }

    fn draw(&self, scene: &Scene) {
        self.system.draw(scene);
        self.stage.drawn.set(Some(Instant::now()));
    }

    forward! {
        fn bounds(&self) -> Bounds<Pixels>;
        fn is_maximized(&self) -> bool;
        fn window_bounds(&self) -> WindowBounds;
        fn content_size(&self) -> Size<Pixels>;
        fn visual_viewport_bounds(&self) -> Bounds<Pixels>;
        fn on_visual_viewport_changed(&self, callback: Box<dyn FnMut()>);
        fn prepare_frame(&self) -> bool;
        fn scale_factor(&self) -> f32;
        fn appearance(&self) -> WindowAppearance;
        fn display(&self) -> Option<Rc<dyn PlatformDisplay>>;
        fn mouse_position(&self) -> Point<Pixels>;
        fn modifiers(&self) -> Modifiers;
        fn capslock(&self) -> Capslock;
        fn prompt(&self, level: PromptLevel, msg: &str, detail: Option<&str>, answers: &[PromptButton]) -> Option<oneshot::Receiver<usize>>;
        fn activate(&self);
        fn request_attention(&self);
        fn is_active(&self) -> bool;
        fn visibility(&self) -> WindowVisibility;
        fn is_hovered(&self) -> bool;
        fn background_appearance(&self) -> WindowBackgroundAppearance;
        fn set_background_appearance(&self, background_appearance: WindowBackgroundAppearance);
        fn minimize(&self);
        fn zoom(&self);
        fn toggle_fullscreen(&self);
        fn is_fullscreen(&self) -> bool;
        fn debug_state(&self) -> serde_json::Value;
        fn frame_waker(&self) -> Option<Rc<dyn Fn()>>;
        fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>);
        fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>);
        fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>);
        fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>);
        fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>);
        fn on_moved(&self, callback: Box<dyn FnMut()>);
        fn on_display_changed(&self, callback: Box<dyn FnMut()>);
        fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>);
        fn on_hit_test_window_control(&self, callback: Box<dyn FnMut() -> Option<WindowControlArea>>);
        fn on_close(&self, callback: Box<dyn FnOnce()>);
        fn on_appearance_changed(&self, callback: Box<dyn FnMut()>);
        fn on_button_layout_changed(&self, callback: Box<dyn FnMut()>);
        fn schedule_frame(&self);
        fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas>;
        fn is_subpixel_rendering_supported(&self) -> bool;
        fn get_title(&self) -> String;
        fn tabbed_windows(&self) -> Option<Vec<SystemWindowTab>>;
        fn tab_bar_visible(&self) -> bool;
        fn set_document_path(&self, path: Option<&Path>);
        fn can_preview_files(&self) -> bool;
        fn preview_file(&self, path: &Path, dismiss_keystrokes: Vec<KeybindingKeystroke>);
        fn toggle_simple_fullscreen(&self);
        fn is_simple_fullscreen(&self) -> bool;
        #[cfg(target_os = "macos")]
        fn set_traffic_light_position(&self, position: Point<Pixels>);
        #[cfg(target_os = "macos")]
        fn set_native_titlebar_visibility(&self, visible: bool);
        fn show_character_palette(&self);
        fn titlebar_double_click(&self, is_resizable: bool, is_minimizable: bool);
        fn on_move_tab_to_new_window(&self, callback: Box<dyn FnMut()>);
        fn on_merge_all_windows(&self, callback: Box<dyn FnMut()>);
        fn on_select_previous_tab(&self, callback: Box<dyn FnMut()>);
        fn on_select_next_tab(&self, callback: Box<dyn FnMut()>);
        fn on_toggle_tab_bar(&self, callback: Box<dyn FnMut()>);
        fn merge_all_windows(&self);
        fn move_tab_to_new_window(&self);
        fn toggle_window_tab_overview(&self);
        fn set_tabbing_identifier(&self, identifier: Option<String>);
        fn native_window_state(&self) -> Option<Vec<u8>>;
        fn restore_native_window_state(&self, state: &[u8]);
        #[cfg(target_os = "windows")]
        fn get_raw_handle(&self) -> windows::Win32::Foundation::HWND;
        fn inner_window_bounds(&self) -> WindowBounds;
        fn request_decorations(&self, decorations: WindowDecorations);
        fn show_window_menu(&self, position: Point<Pixels>);
        fn start_window_move(&self);
        fn can_start_external_drag(&self) -> bool;
        fn start_external_drag(&self, payload: &ExternalDragPayload) -> bool;
        fn start_window_resize(&self, edge: ResizeEdge);
        fn set_exclusive_zone(&self, zone: Pixels);
        fn set_input_region(&self, region: Option<&[Bounds<Pixels>]>);
        fn window_decorations(&self) -> Decorations;
        fn window_controls(&self) -> WindowControls;
        fn set_client_inset(&self, inset: Pixels);
        fn set_client_corner_radii(&self, radii: Corners<Pixels>);
        fn gpu_specs(&self) -> Option<GpuSpecs>;
        fn update_ime_position(&self, bounds: Bounds<Pixels>);
        fn insets(&self) -> WindowInsets;
        fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>);
        fn set_back_handler(&self, callback: Box<dyn FnMut()>);
        fn set_back_enabled(&self, enabled: bool);
        fn show_soft_keyboard(&self);
        fn hide_soft_keyboard(&self);
        fn text_input_state_changed(&self, change: TextInputStateChange);
        fn play_system_bell(&self);
    }

    forward_mut! {
        fn resize(&mut self, size: Size<Pixels>);
        fn set_input_handler(&mut self, input_handler: PlatformInputHandler);
        fn take_input_handler(&mut self) -> Option<PlatformInputHandler>;
        fn set_text_input_configuration(&mut self, configuration: TextInputConfiguration);
        fn set_title(&mut self, title: &str);
        fn set_edited(&mut self, edited: bool);
        fn set_app_id(&mut self, app_id: &str);
        fn map_window(&mut self) -> anyhow::Result<()>;
    }
}
