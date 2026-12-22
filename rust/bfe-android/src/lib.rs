//! Native Android host (`cdylib` JNI + ANativeWindow + EGL/GLES 3.0 + AAudio + Slint)
//! for Battlefront Eternal.

mod audio_android;
mod egl;

use audio_android::AndroidAudio;
use bfe_client::{
    app::{
        battle::{BattleController, BattleTransition},
        frame_pacer::{Display, FramePacer},
        gpu_probe,
        loading::{Handover, Pace, Work},
        settings::AppSettingsStore,
        shell::{ShellHost, ShellTransition},
        slint_ui::SlintHost,
        sync_battle_options, AndroidPad, BattleLoadTarget,
    },
    audio::SharedAudioRouter,
    input::{controller::PadKey, InputTrigger},
    platform_keys::{KeyCode, MouseButton},
    resources::Ranges,
};
use bfe_desktop::{
    discover::inspect_content_for,
    pack::{clean_interrupted_imports, import_pack_with_progress, PackReport},
    paths::DesktopPaths,
};
use bfe_family::GameFamily;
use bfe_interface::hotkeys::ControlContext;
use bfe_render::hud_model::layout::{HudFrame, HudWeapon};
use bfe_shell::{
    audio::ShellAudioMixer,
    screens::{PopupState, ScreenId, TransferKind},
};
use egl::EglState;
use glow::HasContext;
use jni::{
    objects::{JClass, JObject, JString},
    sys::{jboolean, jfloat, jint, jstring, JNI_FALSE, JNI_TRUE},
    JNIEnv,
};
use std::{
    collections::VecDeque,
    ffi::CStr,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender},
        Arc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const ACTION_FIRE_PRIMARY: i32 = 0;
const ACTION_FIRE_SECONDARY: i32 = 1;
const ACTION_JUMP: i32 = 2;
const ACTION_CROUCH: i32 = 3;
const ACTION_RELOAD: i32 = 4;
const ACTION_USE: i32 = 5;
const ACTION_NEXT_WEAPON: i32 = 6;
const ACTION_ZOOM: i32 = 7;
const ACTION_PAUSE: i32 = 8;
const ACTION_SCOREBOARD: i32 = 9;
const ACTION_PERSPECTIVE: i32 = 10;
const ACTION_PRONE: i32 = 11;
const ACTION_NEXT_SECONDARY: i32 = 12;
const ACTION_BLOCK: i32 = 13;
const ACTION_HERO_ACCEPT: i32 = 14;
const ACTION_HERO_DECLINE: i32 = 15;
const ACTION_MAP: i32 = 16;

const UI_REQ_NONE: u8 = 0;
const UI_REQ_IMPORT_PACK: u8 = 1;
const UI_REQ_QUIT: u8 = 2;
const UI_REQ_TOUCH_LAYOUT: u8 = 3;
const UI_REQ_TOUCH_AIM: u8 = 4;

#[derive(Clone, Copy)]
struct SendWindow(*mut ndk_sys::ANativeWindow);

// Ownership of `ANativeWindow` reference is transferred onto the render thread
// (`ANativeWindow_fromSurface` in JNI -> `EglState::create` / `ANativeWindow_release`).
unsafe impl Send for SendWindow {}

enum RenderCommand {
    ControllerAttached { name: String, vendor: Option<u16> },
    ControllerDetached,
    ControllerAxes([f32; 4]),
    ControllerButton(PadKey, bool),
    SurfaceCreated {
        window: SendWindow,
        width: i32,
        height: i32,
        density: f32,
    },
    SurfaceChanged {
        width: i32,
        height: i32,
        density: f32,
    },
    SurfaceDestroyed(SyncSender<()>),
    Pause,
    Resume,
    TouchUi {
        action: i32,
        x_px: f32,
        y_px: f32,
    },
    GameplayAction {
        action_code: i32,
        down: bool,
    },
    BackPressed(SyncSender<bool>),
    LoadContent(PathBuf),
}

#[derive(Default)]
struct SharedTouchInput {
    look_dx: f32,
    look_dy: f32,
    move_x: f32,
    move_y: f32,
    stick_held: bool,
    stick_outside: bool,
}

#[derive(Default)]
struct Telemetry {
    gl_version: String,
    gl_renderer: String,
    gl_vendor: String,
    state_label: String,
    fps: f32,
    last_error: Option<String>,
}

struct HostState {
    files_dir: Option<PathBuf>,
    active_content_dir: Option<PathBuf>,
    render_tx: Option<Sender<RenderCommand>>,
    _render_thread: Option<JoinHandle<()>>,
}

impl Default for HostState {
    fn default() -> Self {
        Self {
            files_dir: None,
            active_content_dir: None,
            render_tx: None,
            _render_thread: None,
        }
    }
}

static HOST: OnceLock<Mutex<HostState>> = OnceLock::new();
static TELEMETRY: OnceLock<Mutex<Telemetry>> = OnceLock::new();
static TOUCH_INPUT: OnceLock<Mutex<SharedTouchInput>> = OnceLock::new();
static IN_GAMEPLAY: AtomicBool = AtomicBool::new(false);
static MAP_TOUCH_BOUNDS: Mutex<Option<[f32; 4]>> = Mutex::new(None);
static TOUCH_CONTEXT: AtomicU8 = AtomicU8::new(0);
static TOUCH_SPRINT_ACTIVE: AtomicBool = AtomicBool::new(false);
static TOUCH_AIM_ASSIST: AtomicBool = AtomicBool::new(false);
static HERO_OFFER: Mutex<String> = Mutex::new(String::new());
static CONTENT_READY: AtomicBool = AtomicBool::new(false);
static PAUSED_FLAG: AtomicBool = AtomicBool::new(false);
static PENDING_UI_REQUEST: AtomicU8 = AtomicU8::new(UI_REQ_NONE);

fn host_state() -> &'static Mutex<HostState> {
    HOST.get_or_init(|| Mutex::new(HostState::default()))
}

fn set_active_content_dir(dir: Option<PathBuf>) {
    if let Ok(mut host) = host_state().lock() {
        host.active_content_dir = dir;
    }
}

fn telemetry() -> &'static Mutex<Telemetry> {
    TELEMETRY.get_or_init(|| {
        Mutex::new(Telemetry {
            state_label: "Initializing".to_string(),
            ..Telemetry::default()
        })
    })
}

fn touch_input() -> &'static Mutex<SharedTouchInput> {
    TOUCH_INPUT.get_or_init(|| Mutex::new(SharedTouchInput::default()))
}

fn init_logging_and_panic_hook() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        #[cfg(target_os = "android")]
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("BfeNative"),
        );

        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let msg = format!("RUST PANIC: {info}");
            log::error!("{msg}");
            if let Ok(mut t) = telemetry().lock() {
                t.last_error = Some(msg);
            }
            prev_hook(info);
        }));
    });
}

fn set_status_label(label: &str) {
    if let Ok(mut t) = telemetry().lock() {
        t.state_label = label.to_string();
    }
}

fn set_last_error(err: impl Into<String>) {
    let msg = err.into();
    log::error!("{msg}");
    if let Ok(mut t) = telemetry().lock() {
        t.last_error = Some(msg);
    }
}

fn clear_last_error() {
    if let Ok(mut t) = telemetry().lock() {
        t.last_error = None;
    }
}

fn slint_scale_for(width: i32, height: i32, _density: f32) -> f32 {
    let min_dim = width.min(height).max(1) as f32;
    (min_dim / 720.0).clamp(1.0, 2.5)
}

fn build_android_paths(files_dir: &Path, active_content: Option<&Path>) -> DesktopPaths {
    let managed_content_dir = files_dir.join("content");
    let content_root = active_content
        .map(Path::to_path_buf)
        .unwrap_or_else(|| managed_content_dir.clone());
    DesktopPaths {
        user_data_dir: files_dir.to_path_buf(),
        user_data: files_dir.to_path_buf(),
        managed_content_dir,
        content_root,
        settings_file: files_dir.join("desktop-settings.json"),
        player_settings_file: files_dir.join("player-settings.json"),
        timings_file: files_dir.join("prepare-timings.json"),
        prepare_log_file: files_dir.join("logs").join("prepare.log"),
        update_root: None,
        project_root: files_dir.to_path_buf(),
    }
}

struct AndroidContentCandidate {
    dir: PathBuf,
    families: usize,
    maps: usize,
}

fn inspect_android_content_dir(dir: &Path) -> Option<AndroidContentCandidate> {
    if !dir.is_dir() {
        return None;
    }
    let mut families = 0usize;
    let mut maps = 0usize;
    for family in GameFamily::ALL {
        if let Some(info) = inspect_content_for(dir, family) {
            families += 1;
            maps += info.maps.len();
        }
    }
    (families > 0).then(|| AndroidContentCandidate {
        dir: dir.to_path_buf(),
        families,
        maps,
    })
}

fn has_prepared_content(dir: &Path) -> bool {
    inspect_android_content_dir(dir).is_some()
}

fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn cleanup_obsolete_content_dirs(files_dir: &Path, active_dir: &Path) {
    let content_base = files_dir.join("content");
    let base_canon = canonical_or_self(&content_base);
    let active_canon = canonical_or_self(active_dir);
    if active_canon == base_canon || active_canon.parent() != Some(base_canon.as_path()) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&base_canon) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || canonical_or_self(&path) == active_canon {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with("content-") {
            match std::fs::remove_dir_all(&path) {
                Ok(()) => log::info!("Removed obsolete content folder {}", path.display()),
                Err(err) => {
                    log::warn!("Could not remove obsolete content folder {}: {err}", path.display());
                }
            }
        }
    }
}

fn discover_android_content(files_dir: &Path, saved_dir: Option<&str>) -> Option<PathBuf> {
    let saved_canon = saved_dir.map(|s| canonical_or_self(Path::new(s)));
    let content_base = files_dir.join("content");
    let base_canon = canonical_or_self(&content_base);
    let mut candidates: Vec<(PathBuf, AndroidContentCandidate)> = Vec::new();
    let mut push_if_new = |dir: &Path| {
        let canon = canonical_or_self(dir);
        if candidates.iter().any(|(existing, _)| *existing == canon) {
            return;
        }
        if let Some(candidate) = inspect_android_content_dir(dir) {
            candidates.push((canon, candidate));
        }
    };

    if let Some(saved) = saved_dir {
        push_if_new(Path::new(saved));
    }
    push_if_new(&content_base);
    if let Ok(entries) = std::fs::read_dir(&content_base) {
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for p in dirs {
            push_if_new(&p);
        }
    }

    candidates
        .into_iter()
        .max_by(|(canon_a, a), (canon_b, b)| {
            let key = |canon: &PathBuf, c: &AndroidContentCandidate| {
                let is_saved = saved_canon.as_ref().is_some_and(|s| s == canon);
                let is_managed_sub = canon != &base_canon;
                (c.families, is_saved, is_managed_sub, c.maps, canon.clone())
            };
            key(canon_a, a).cmp(&key(canon_b, b))
        })
        .map(|(_, c)| c.dir)
}

fn trigger_input(input: &mut bfe_client::input::BattleInput, trig: Option<InputTrigger>, down: bool) {
    let Some(t) = trig else { return };
    match t {
        InputTrigger::Key(k) => input.key(k, down),
        InputTrigger::Mouse(b) => {
            let mb = match b {
                0 => MouseButton::Left,
                1 => MouseButton::Middle,
                2 => MouseButton::Right,
                3 => MouseButton::Back,
                4 => MouseButton::Forward,
                _ => return,
            };
            input.mouse(mb, down);
        }
        InputTrigger::WheelUp => {
            if down {
                input.wheel(1.0);
            }
        }
        InputTrigger::WheelDown => {
            if down {
                input.wheel(-1.0);
            }
        }
        InputTrigger::None => {}
    }
}

fn first_or(slot: &[InputTrigger], fallback: InputTrigger) -> Option<InputTrigger> {
    Some(slot.first().copied().unwrap_or(fallback))
}

fn map_touch_stick(move_x: f32, move_y: f32, ground_vehicle: bool) -> [bool; 4] {
    const STICK_DEADZONE: f32 = 0.25;
    if !ground_vehicle {
        return [
            move_y > STICK_DEADZONE,
            move_y < -STICK_DEADZONE,
            move_x > STICK_DEADZONE,
            move_x < -STICK_DEADZONE,
        ];
    }
    if move_x.hypot(move_y) <= STICK_DEADZONE {
        return [false; 4];
    }
    let ax = move_x.abs();
    let ay = move_y.abs();
    if ay >= ax * 0.7 {
        [move_y > 0.0, move_y < 0.0, false, false]
    } else if ax > 0.45 {
        [false, false, move_x > 0.0, move_x < 0.0]
    } else {
        [false; 4]
    }
}

enum EngineState {
    NoContent,
    Shell,
    BattleLoading {
        target: BattleLoadTarget,
        work: Box<Work>,
    },
    Battle(Box<BattleController>),
}

struct RenderRuntime {
    files_dir: PathBuf,
    settings: AppSettingsStore,
    audio_router: Arc<SharedAudioRouter>,
    audio: Option<AndroidAudio>,
    egl: Option<EglState>,
    shell: Option<Box<ShellHost>>,
    ui: Option<SlintHost>,
    state: EngineState,
    width: i32,
    height: i32,
    density: f32,
    slint_scale: f32,
    paused: bool,
    gpu_probed: bool,
    pacer: FramePacer,
    display: Display,
    last_frame: Instant,
    fps_window_start: Instant,
    fps_frames: u32,
    loading_drawn: f64,
    stick_held: [bool; 4],
    fire_primary_held: bool,
    fire_secondary_held: bool,
    last_fire_pulse: Instant,
    queued_actions: VecDeque<(i32, bool)>,
    controller: AndroidPad,
}

impl RenderRuntime {
    fn new(files_dir: PathBuf) -> Self {
        let managed = files_dir.join("content");
        let _ = std::fs::create_dir_all(&managed);
        let _ = std::fs::create_dir_all(files_dir.join("logs"));

        let initial_paths = build_android_paths(&files_dir, None);
        let mut settings = AppSettingsStore::load(initial_paths);
        let saved_dir = settings
            .desktop
            .chosen_content_dir
            .clone()
            .or_else(|| settings.desktop.content_dir.clone());
        if let Some(found) =
            discover_android_content(&files_dir, saved_dir.as_deref())
        {
            log::info!("Discovered prepared content at {}", found.display());
            set_active_content_dir(Some(found.clone()));
            settings.paths.content_root = found;
        } else {
            set_active_content_dir(None);
        }

        let audio_router = SharedAudioRouter::new();
        let now = Instant::now();
        Self {
            files_dir,
            settings,
            audio_router,
            audio: None,
            egl: None,
            shell: None,
            ui: None,
            state: EngineState::NoContent,
            width: 1280,
            height: 720,
            density: 1.0,
            slint_scale: 1.0,
            paused: false,
            gpu_probed: false,
            pacer: FramePacer::new(60.0),
            display: Display::default(),
            last_frame: now,
            fps_window_start: now,
            fps_frames: 0,
            loading_drawn: 0.0,
            stick_held: [false; 4],
            fire_primary_held: false,
            fire_secondary_held: false,
            last_fire_pulse: now,
            queued_actions: VecDeque::new(),
            controller: AndroidPad::default(),
        }
    }

    fn reset_pacer(&mut self) {
        self.pacer.reset();
        self.last_frame = Instant::now();
    }

    fn init_or_recreate_surface(
        &mut self,
        window: *mut ndk_sys::ANativeWindow,
        width: i32,
        height: i32,
        density: f32,
    ) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.density = if density > 0.0 { density } else { 1.0 };
        self.slint_scale = slint_scale_for(self.width, self.height, self.density);

        if let Some(egl) = &mut self.egl {
            if self.shell.is_some() && self.ui.is_some() {
                unsafe { ndk_sys::ANativeWindow_acquire(window) };
                match unsafe { egl.recreate_surface(window) } {
                    Ok(()) => {
                        unsafe { ndk_sys::ANativeWindow_release(window) };
                        let (qw, qh) = egl.query_size();
                        if qw > 0 && qh > 0 {
                            self.width = qw;
                            self.height = qh;
                            self.slint_scale = slint_scale_for(qw, qh, self.density);
                        }
                        log::info!(
                            "Recreated EGLSurface cleanly ({}x{}, scale={:.2})",
                            self.width,
                            self.height,
                            self.slint_scale
                        );
                        self.resize_hosts();
                        return;
                    }
                    Err(err) => {
                        log::warn!("recreate_surface failed ({err}); rebuilding EGL/UI stack");
                        set_last_error(format!("recreate_surface failed: {err}"));
                    }
                }
            } else {
                log::warn!("Partial EGL initialization detected; rebuilding EGL/UI stack");
            }
            self.state = EngineState::NoContent;
            self.ui = None;
            self.shell = None;
            self.egl = None;
        }

        let egl = match unsafe { EglState::create(window) } {
            Ok(s) => s,
            Err(err) => {
                set_last_error(format!("EglState::create failed: {err}"));
                return;
            }
        };

        let (qw, qh) = egl.query_size();
        if qw > 0 && qh > 0 {
            self.width = qw;
            self.height = qh;
            self.slint_scale = slint_scale_for(qw, qh, self.density);
        }

        let gl = egl.make_glow();
        let (vendor, renderer, version) = egl.gl_info(&gl);
        log::info!(
            "Initialized {version} | Vendor={vendor} | Renderer={renderer} ({}x{}, slint_scale={:.2})",
            self.width,
            self.height,
            self.slint_scale
        );
        if let Ok(mut t) = telemetry().lock() {
            t.gl_version = version;
            t.gl_renderer = renderer.clone();
            t.gl_vendor = vendor.clone();
        }

        if !self.gpu_probed {
            self.gpu_probed = true;
            let fill = gpu_probe::fill_ms_per_mpix(&gl);
            if let Err(err) = self.settings.adopt_gpu_preset(&renderer, &vendor, fill) {
                log::warn!("adopt_gpu_preset failed: {err}");
            }
            let proc_name: &CStr = if gl.version().is_embedded {
                c"glMultiDrawElementsEXT"
            } else {
                c"glMultiDrawElements"
            };
            Ranges::install_multi_draw(&gl, egl.get_proc_address(proc_name));
        }

        if self.audio.is_none() {
            self.audio = Some(AndroidAudio::start(Arc::clone(&self.audio_router)));
        }

        let size = [self.width, self.height];
        let mut shell = match ShellHost::new(size, &self.settings, None, || egl.make_glow()) {
            Ok(mut s) => {
                if let Err(err) = s.resize(size, self.slint_scale as f64, || egl.make_glow()) {
                    log::warn!("Initial ShellHost::resize warning: {err}");
                }
                Box::new(s)
            }
            Err(err) => {
                set_last_error(format!("ShellHost::new failed: {err}"));
                self.egl = Some(egl);
                return;
            }
        };

        let mut ui = match SlintHost::new_android(
            egl.proc_loader(),
            egl.make_glow(),
            [self.width as u32, self.height as u32],
            self.slint_scale,
        ) {
            Ok(host) => host,
            Err(err) => {
                set_last_error(format!("SlintHost::new_android failed: {err}"));
                self.shell = Some(shell);
                self.egl = Some(egl);
                return;
            }
        };

        let saved_dir = self
            .settings
            .desktop
            .chosen_content_dir
            .clone()
            .or_else(|| self.settings.desktop.content_dir.clone());
        let content_dir = discover_android_content(&self.files_dir, saved_dir.as_deref());
        if let Some(dir) = content_dir {
            match shell.load_prepared_content(&dir, &self.settings, &self.audio_router) {
                Ok(()) => {
                    log::info!("Loaded prepared content from {}", dir.display());
                    set_active_content_dir(Some(dir.clone()));
                    let dir_str = dir.to_string_lossy().into_owned();
                    self.settings.paths.content_root = dir.clone();
                    self.settings.desktop.chosen_content_dir = Some(dir_str.clone());
                    self.settings.desktop.content_dir = Some(dir_str);
                    let _ = self.settings.save_desktop();
                    ui.set_shell_visible(true);
                    ui.sync_shell(&mut shell, true);
                    self.state = EngineState::Shell;
                    CONTENT_READY.store(true, Ordering::Release);
                    set_status_label("Menu");
                    clear_last_error();
                }
                Err(err) => {
                    log::error!("load_prepared_content failed: {err}");
                    set_last_error(format!("load_prepared_content failed: {err}"));
                    ui.set_shell_visible(false);
                    self.state = EngineState::NoContent;
                    CONTENT_READY.store(false, Ordering::Release);
                    set_status_label("NoContent");
                }
            }
        } else {
            log::info!("No prepared .bfepack content found yet; waiting for import");
            ui.set_shell_visible(false);
            self.state = EngineState::NoContent;
            CONTENT_READY.store(false, Ordering::Release);
            set_status_label("NoContent");
            clear_last_error();
        }

        self.shell = Some(shell);
        self.ui = Some(ui);
        self.egl = Some(egl);
    }

    fn resize_hosts(&mut self) {
        let Some(egl) = &self.egl else { return };
        let size = [self.width, self.height];
        if let Some(shell) = &mut self.shell {
            if let Err(err) = shell.resize(size, self.slint_scale as f64, || egl.make_glow()) {
                log::warn!("ShellHost::resize failed: {err}");
            }
        }
        if let EngineState::Battle(battle) = &mut self.state {
            if let Err(err) = battle.resize(size, self.slint_scale as f64, || egl.make_glow()) {
                log::warn!("BattleController::resize failed: {err}");
            }
        }
        if let Some(ui) = &mut self.ui {
            ui.resize_android(
                self.width.max(1) as u32,
                self.height.max(1) as u32,
                self.slint_scale,
            );
        }
    }

    fn load_content_dir(&mut self, content_dir: PathBuf) {
        if let Some(latest) = host_state()
            .lock()
            .ok()
            .and_then(|h| h.active_content_dir.clone())
        {
            if canonical_or_self(&latest) != canonical_or_self(&content_dir) {
                log::info!(
                    "Skipping superseded content dir {} (active={})",
                    content_dir.display(),
                    latest.display()
                );
                return;
            }
        }
        if !has_prepared_content(&content_dir) {
            set_last_error(format!(
                "Imported content has no prepared SWBF1 or SWBF2 data: {}",
                content_dir.display()
            ));
            return;
        }
        set_active_content_dir(Some(content_dir.clone()));
        let dir_str = content_dir.to_string_lossy().into_owned();
        self.settings.paths.content_root = content_dir.clone();
        self.settings.desktop.chosen_content_dir = Some(dir_str.clone());
        self.settings.desktop.content_dir = Some(dir_str);
        let _ = self.settings.save_desktop();

        let Some(shell) = &mut self.shell else {
            CONTENT_READY.store(false, Ordering::Release);
            return;
        };
        match shell.load_prepared_content(&content_dir, &self.settings, &self.audio_router) {
            Ok(()) => {
                log::info!("Transitioning to Shell with {}", content_dir.display());
                cleanup_obsolete_content_dirs(&self.files_dir, &content_dir);
                if let Some(ui) = &mut self.ui {
                    ui.set_shell_visible(true);
                    ui.sync_shell(shell, true);
                }
                self.state = EngineState::Shell;
                self.reset_pacer();
                CONTENT_READY.store(true, Ordering::Release);
                set_status_label("Menu");
                clear_last_error();
            }
            Err(err) => {
                set_last_error(format!("Failed loading content: {err}"));
            }
        }
    }

    fn restore_shell_audio(&self, content_dir: &Path) {
        if let Some(shell) = &self.shell {
            let mut mixer = ShellAudioMixer::new(&shell.app.data, Some(content_dir));
            mixer.set_volumes(
                shell.app.settings.master_volume,
                shell.app.settings.music_volume,
                shell.app.settings.interface_volume,
            );
            self.audio_router.set_live(None);
            self.audio_router.set_shell(Some(mixer));
            bfe_client::audio::want_channels(2);
        }
    }

    fn begin_instant_loading(
        &mut self,
        request: bfe_shell::launch::BattleRequest,
        playlist_index: usize,
        restore_on_error: Option<&Path>,
    ) {
        let planned = request.battle_at(playlist_index);
        let map_id = planned.map.to_string();
        log::info!("Starting Instant Action battle on map={map_id}");
        let prep_err = self
            .shell
            .as_mut()
            .and_then(|shell| shell.prepare_instant_loading(planned, &self.audio_router).err())
            .map(|err| {
                let msg = if restore_on_error.is_some() {
                    format!("ADMISSION FAILED: {err}")
                } else {
                    self.shell
                        .as_ref()
                        .map(|s| s.app.cannot_play_message(planned.family, planned.map))
                        .unwrap_or_else(|| format!("ADMISSION FAILED: {err}"))
                };
                (err, msg)
            });
        if let Some((err, message)) = prep_err {
            log::warn!("Cannot start Instant Action {map_id}: {err}");
            if let Some(content_dir) = restore_on_error {
                self.restore_shell_audio(content_dir);
            }
            if let Some(shell) = &mut self.shell {
                if restore_on_error.is_some() {
                    shell.app.stack = vec![ScreenId::Main];
                }
                shell.app.popup = Some(PopupState::Notice { message });
                if restore_on_error.is_some() {
                    shell.app.rebuild_cached_rows();
                }
            }
            if restore_on_error.is_some() {
                if let Some(ui) = &mut self.ui {
                    ui.set_shell_visible(true);
                }
                self.state = EngineState::Shell;
                self.reset_pacer();
                set_status_label("Menu");
            }
            return;
        }
        if let Some(ui) = &mut self.ui {
            ui.set_shell_visible(false);
        }
        self.state = EngineState::BattleLoading {
            target: BattleLoadTarget::InstantAction {
                request,
                playlist_index,
            },
            work: Box::default(),
        };
        set_status_label(&format!("Loading:{map_id}"));
    }

    fn apply_shell_transition(&mut self, transition: Option<ShellTransition>) {
        let Some(transition) = transition else { return };
        match transition {
            ShellTransition::PlayReplay(_) => {
                if let Some(shell) = &mut self.shell {
                    shell.app.popup = Some(PopupState::Notice {
                        message: "REPLAY PLAYBACK IS NOT AVAILABLE ON ANDROID YET.".into(),
                    });
                }
            }
            ShellTransition::StartInstantAction(request) => {
                self.begin_instant_loading(request, 0, None);
            }
            ShellTransition::StartOnline(launch) => {
                let map_label = if launch.map.is_empty() {
                    "online".to_string()
                } else {
                    launch.map.clone()
                };
                log::info!(
                    "Joining online server {} ({map_label})",
                    launch.address.as_deref().unwrap_or("direct")
                );
                if let Some(shell) = &mut self.shell {
                    shell.prepare_map_loading(&launch.map, &self.audio_router);
                }
                if let Some(ui) = &mut self.ui {
                    ui.set_shell_visible(false);
                }
                self.state = EngineState::BattleLoading {
                    target: BattleLoadTarget::Online { launch },
                    work: Box::default(),
                };
                set_status_label(&format!("Loading:{map_label}"));
            }
            ShellTransition::StartHost(_options, _launch) => {
                if let Some(shell) = &mut self.shell {
                    shell.app.popup = Some(PopupState::Notice {
                        message: "LOCAL SERVER HOSTING IS NOT AVAILABLE ON ANDROID YET. JOIN AN ONLINE SERVER OR PLAY INSTANT ACTION.".into(),
                    });
                }
            }
            ShellTransition::Choice(_, _) => {}
            ShellTransition::ContentTransfer(TransferKind::Import)
            | ShellTransition::AddGame(_)
            | ShellTransition::ManageContent => {
                PENDING_UI_REQUEST.store(UI_REQ_IMPORT_PACK, Ordering::Release);
            }
            ShellTransition::ContentTransfer(TransferKind::Export) => {
                if let Some(shell) = &mut self.shell {
                    shell.app.popup = Some(PopupState::Notice {
                        message: "CONTENT EXPORT IS NOT AVAILABLE ON ANDROID YET.".into(),
                    });
                }
            }
            ShellTransition::HostCloseDecision(_) => {}
            ShellTransition::Exit => {
                PENDING_UI_REQUEST.store(UI_REQ_QUIT, Ordering::Release);
            }
        }
    }

    fn apply_battle_transition(&mut self, transition: BattleTransition) {
        let content_dir = self
            .shell
            .as_ref()
            .and_then(|s| s.content_dir.clone())
            .unwrap_or_else(|| self.settings.paths.content_root.clone());

        self.stick_held = [false; 4];
        TOUCH_SPRINT_ACTIVE.store(false, Ordering::Release);
        self.fire_primary_held = false;
        self.fire_secondary_held = false;
        self.queued_actions.clear();
        IN_GAMEPLAY.store(false, Ordering::Release);
        TOUCH_CONTEXT.store(0, Ordering::Release);
        if let Ok(mut offer) = HERO_OFFER.lock() {
            offer.clear();
        }

        match transition {
            BattleTransition::NextPlaylistBattle { request } => {
                let playlist_index = request.playlist.as_ref().map_or(0, |p| p.round);
                self.begin_instant_loading(request, playlist_index, Some(&content_dir));
            }
            BattleTransition::RestartMission {
                request,
                playlist_index,
            } => {
                self.begin_instant_loading(request, playlist_index, Some(&content_dir));
            }
            BattleTransition::NextOnlineBattle { launch } => {
                let map = launch.map.clone();
                if let Some(shell) = &mut self.shell {
                    shell.prepare_map_loading(&map, &self.audio_router);
                }
                self.state = EngineState::BattleLoading {
                    target: BattleLoadTarget::Online { launch },
                    work: Box::default(),
                };
                set_status_label(&format!("Loading:{map}"));
            }
            BattleTransition::QuitToMainMenu => {
                self.restore_shell_audio(&content_dir);
                if let Some(shell) = &mut self.shell {
                    shell.app.settings.menu_theme =
                        self.settings.player.shell.menu_theme.clone();
                    shell.app.stack = vec![ScreenId::Main];
                    shell.app.rebuild_cached_rows();
                }
                if let Some(ui) = &mut self.ui {
                    ui.set_shell_visible(true);
                }
                self.state = EngineState::Shell;
                self.reset_pacer();
                set_status_label("Menu");
            }
            BattleTransition::SitOutOnline => {
                self.restore_shell_audio(&content_dir);
                if let Some(shell) = &mut self.shell {
                    shell.app.push_screen(ScreenId::Multiplayer);
                    shell.app.popup = Some(PopupState::Notice {
                        message: "THIS SERVER SWITCHED TO GAME DATA NOT LOADED ON THIS DEVICE.".into(),
                    });
                    shell.app.rebuild_cached_rows();
                }
                if let Some(ui) = &mut self.ui {
                    ui.set_shell_visible(true);
                }
                self.state = EngineState::Shell;
                self.reset_pacer();
                set_status_label("Menu");
            }
            BattleTransition::LeaveOnline { reason } => {
                self.restore_shell_audio(&content_dir);
                if let Some(shell) = &mut self.shell {
                    shell.app.push_screen(ScreenId::Multiplayer);
                    if let Some(msg) = reason {
                        shell.app.popup = Some(PopupState::Notice {
                            message: format!("DISCONNECTED: {msg}"),
                        });
                    }
                    shell.app.rebuild_cached_rows();
                }
                if let Some(ui) = &mut self.ui {
                    ui.set_shell_visible(true);
                }
                self.state = EngineState::Shell;
                self.reset_pacer();
                set_status_label("Menu");
            }
            BattleTransition::ExitToWindows => {
                self.restore_shell_audio(&content_dir);
                if let Some(ui) = &mut self.ui {
                    ui.set_shell_visible(true);
                }
                self.state = EngineState::Shell;
                PENDING_UI_REQUEST.store(UI_REQ_QUIT, Ordering::Release);
            }
        }
    }

    fn handle_touch_ui(&mut self, action: i32, x_px: f32, y_px: f32) {
        if action == 0 {
            if let Some(ui) = &mut self.ui {
                ui.set_keyboard_nav(false);
            }
        }
        let consumed = self
            .ui
            .as_mut()
            .is_some_and(|ui| ui.touch_event(action, x_px, y_px, self.slint_scale));

        let shell_transition = if let (Some(ui), Some(shell)) = (&mut self.ui, &mut self.shell) {
            ui.drain_actions(shell, &mut self.settings, &self.audio_router)
        } else {
            None
        };
        if shell_transition.is_some() {
            self.apply_shell_transition(shell_transition);
        }

        let in_shell = matches!(self.state, EngineState::Shell);
        if let (Some(ui), Some(shell)) = (&mut self.ui, &mut self.shell) {
            ui.sync_shell(shell, in_shell);
        }

        if let (Some(ui), EngineState::Battle(battle)) = (&mut self.ui, &mut self.state) {
            ui.drain_battle_actions(battle, &mut self.settings);
        }
        if let EngineState::Battle(battle) = &mut self.state {
            sync_battle_options(battle, &mut self.shell, &mut self.ui, &self.settings);
            if let Some(ui) = &mut self.ui {
                ui.sync_battle(battle);
            }
        }

        if consumed {
            return;
        }

        match &mut self.state {
            EngineState::Shell => {
                if let Some(shell) = &mut self.shell {
                    let lx =
                        x_px as f64 * shell.layout_size[0].max(1) as f64 / self.width.max(1) as f64;
                    let ly = y_px as f64 * shell.layout_size[1].max(1) as f64
                        / self.height.max(1) as f64;
                    if action == 0 || action == 2 {
                        shell.handle_cursor_move(lx, ly);
                    }
                    if action == 0 {
                        let t = shell.handle_mouse_button(
                            0,
                            lx,
                            ly,
                            &mut self.settings,
                            &self.audio_router,
                        );
                        self.apply_shell_transition(t);
                    }
                }
            }
            EngineState::Battle(battle) => {
                let bx = x_px as f64 * battle.size[0].max(1) as f64 / self.width.max(1) as f64;
                let by = y_px as f64 * battle.size[1].max(1) as f64 / self.height.max(1) as f64;
                battle.handle_cursor_move(bx, by, true);
                if action == 0 {
                    battle.handle_mouse_button(0, true, &mut self.settings);
                } else if action == 1 || action == 3 {
                    battle.handle_mouse_button(0, false, &mut self.settings);
                }
            }
            _ => {}
        }
    }

    fn handle_back_pressed(&mut self) -> bool {
        match &mut self.state {
            EngineState::NoContent => false,
            EngineState::BattleLoading { .. } => true,
            EngineState::Shell => {
                let transition = if let Some(shell) = &mut self.shell {
                    let has_modal_or_depth = shell.app.popup.is_some()
                        || shell.app.stack.len() > 1
                        || self.ui.as_ref().is_some_and(|u| u.modal_open())
                        || shell.is_interface_options_active();
                    if has_modal_or_depth {
                        Some(shell.handle_key("Escape", &mut self.settings, &self.audio_router))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(t) = transition {
                    self.apply_shell_transition(t);
                    if let (Some(ui), Some(shell)) = (&mut self.ui, &mut self.shell) {
                        ui.sync_shell(shell, matches!(self.state, EngineState::Shell));
                    }
                    return true;
                }
                false
            }
            EngineState::Battle(battle) => {
                if battle.options_open {
                    if let Some(shell) = &mut self.shell {
                        let _ = shell.handle_key("Escape", &mut self.settings, &self.audio_router);
                    }
                    sync_battle_options(battle, &mut self.shell, &mut self.ui, &self.settings);
                } else {
                    battle.handle_key("Escape", true, false, &mut self.settings);
                    battle.handle_key("Escape", false, false, &mut self.settings);
                }
                true
            }
        }
    }

    fn pad_gameplay(&self) -> bool {
        matches!(&self.state, EngineState::Battle(battle)
            if !battle.is_overlay_open() && !battle.options_open)
            && !self.ui.as_ref().is_some_and(SlintHost::battle_overlay_visible)
    }

    fn detach_controller(&mut self) {
        let battle = match &mut self.state {
            EngineState::Battle(battle) => Some(battle.as_mut()),
            _ => None,
        };
        self.controller.detach(battle, &mut self.settings);
    }

    fn controller_button(&mut self, key: PadKey, down: bool) {
        if self.paused {
            return;
        }
        self.controller.sync_options(&self.settings, self.shell.as_deref_mut());
        let gameplay = self.pad_gameplay();
        if !gameplay {
            AndroidPad::keyboard_navigation(self.ui.as_mut(), down);
        }
        match &mut self.state {
            EngineState::Shell => {
                let transition = self.shell.as_mut().and_then(|shell| {
                    self.controller.shell_button(key, down, shell, self.ui.as_mut(), &mut self.settings, &self.audio_router)
                });
                self.apply_shell_transition(transition);
            }
            EngineState::Battle(battle) => {
                self.controller.battle_button(key, down, battle, gameplay, self.shell.as_deref_mut(), &mut self.settings);
                sync_battle_options(battle, &mut self.shell, &mut self.ui, &self.settings);
            }
            _ => {}
        }
    }

    fn controller_frame(&mut self, now: Instant) {
        self.controller.sync_options(&self.settings, self.shell.as_deref_mut());
        let gameplay = self.pad_gameplay();
        if let EngineState::Battle(battle) = &mut self.state {
            self.controller.battle_frame(battle, gameplay, &mut self.settings);
        }
        if let Some(key) = self.controller.navigation(now, gameplay) {
            self.controller_button(key, true);
            self.controller_button(key, false);
        }
    }

    fn flush_gameplay_touch(&mut self) {
        let EngineState::Battle(battle) = &mut self.state else {
            self.stick_held = [false; 4];
            TOUCH_SPRINT_ACTIVE.store(false, Ordering::Release);
            self.fire_primary_held = false;
            self.fire_secondary_held = false;
            self.queued_actions.clear();
            return;
        };

        let gameplay_active = !battle.is_overlay_open()
            && !battle.options_open
            && !self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.battle_overlay_visible());

        if !gameplay_active {
            if self.stick_held.iter().any(|&v| v) {
                self.stick_held = [false; 4];
            }
            battle.input.set_touch_move([false; 4]);
            battle.input.set_touch_sprint(None);
            TOUCH_SPRINT_ACTIVE.store(false, Ordering::Release);
            self.fire_primary_held = false;
            self.fire_secondary_held = false;
            // Still process Pause or Scoreboard toggle actions safely when overlays are open.
            while let Some((code, down)) = self.queued_actions.pop_front() {
                match code {
                    ACTION_PAUSE if down => {
                        battle.handle_key("Escape", true, false, &mut self.settings);
                        battle.handle_key("Escape", false, false, &mut self.settings);
                    }
                    ACTION_SCOREBOARD => {
                        battle.handle_key("Tab", down, false, &mut self.settings);
                    }
                    ACTION_HERO_ACCEPT if down => {
                        battle.respond_hero_offer(true);
                        if let Ok(mut offer) = HERO_OFFER.lock() {
                            offer.clear();
                        }
                    }
                    ACTION_HERO_DECLINE if down => {
                        battle.respond_hero_offer(false);
                        if let Ok(mut offer) = HERO_OFFER.lock() {
                            offer.clear();
                        }
                    }
                    _ => {}
                }
            }
            if let Ok(mut t) = touch_input().lock() {
                t.look_dx = 0.0;
                t.look_dy = 0.0;
            }
            return;
        }

        let (look_dx, look_dy, move_x, move_y, stick_held, stick_outside) = if let Ok(mut t) = touch_input().lock() {
            let res = (t.look_dx, t.look_dy, t.move_x, t.move_y, t.stick_held, t.stick_outside);
            t.look_dx = 0.0;
            t.look_dy = 0.0;
            res
        } else {
            (0.0, 0.0, 0.0, 0.0, false, false)
        };

        let flight_mode = battle.input.device.flight_mode;
        let context = battle.input.context().map(|_| battle.controller_context());
        let swbf2 = context.is_some();
        let in_vehicle = flight_mode
            || matches!(
                context,
                Some(
                    ControlContext::Vehicle
                        | ControlContext::Turret
                        | ControlContext::Starfighter
                )
            )
            || battle.scene.bridge.hud_model.input[HudFrame::VEHICLE] != 0.0
            || battle.scene.bridge.hud_model.input[HudFrame::MOUNT] != 0.0;

        let aiming = look_dx.abs() > f32::EPSILON || look_dy.abs() > f32::EPSILON;
        if TOUCH_AIM_ASSIST.load(Ordering::Acquire) && !in_vehicle && (aiming || self.fire_primary_held) {
            let (x, y) = battle.assist_touch_look(look_dx, look_dy, &self.settings);
            battle.input.motion(x, y);
        } else if aiming {
            let look_mult = if in_vehicle { 2.2 } else { 1.0 };
            battle
                .input
                .motion((look_dx * look_mult) as f64, (look_dy * look_mult) as f64);
        }

        // A press and release can both arrive between two frames. Keep sprint off for that shot.
        let infantry_firing = context == Some(ControlContext::Infantry) && (
            self.fire_primary_held || self.fire_secondary_held ||
            self.queued_actions.iter().any(|&(code, down)|
                down && matches!(code, ACTION_FIRE_PRIMARY | ACTION_FIRE_SECONDARY))
        );
        let ground_stick = if swbf2 {
            matches!(context, Some(ControlContext::Vehicle | ControlContext::Turret))
        } else {
            in_vehicle && !flight_mode
        };
        let mut desired = map_touch_stick(move_x, move_y, ground_stick);
        if matches!(context, Some(ControlContext::Infantry | ControlContext::Jedi))
            && stick_held && stick_outside && !infantry_firing && desired[0]
            && move_x.abs() < 0.577 * move_y
        {
            // Within the mover's sprint-start cone, keep the digital stick
            // from reporting full strafe for a small sideways deflection.
            desired[2..].fill(false);
        }
        if swbf2 {
            // Refresh held directions even if a spawn or overlay cleared input
            // while the same touch was held.
            battle.input.set_touch_move(desired);
        } else if desired != self.stick_held {
            let axis_triggers = if flight_mode {
                [
                    first_or(&battle.input.device.flight.throttle, InputTrigger::Key(KeyCode::KeyW)),
                    first_or(&battle.input.device.flight.brake, InputTrigger::Key(KeyCode::KeyS)),
                    first_or(&battle.input.device.flight.roll_right, InputTrigger::Key(KeyCode::KeyD)),
                    first_or(&battle.input.device.flight.roll_left, InputTrigger::Key(KeyCode::KeyA)),
                ]
            } else {
                [
                    first_or(&battle.input.device.ground.forward_plus, InputTrigger::Key(KeyCode::KeyW)),
                    first_or(&battle.input.device.ground.forward_minus, InputTrigger::Key(KeyCode::KeyS)),
                    first_or(&battle.input.device.ground.right_plus, InputTrigger::Key(KeyCode::KeyD)),
                    first_or(&battle.input.device.ground.right_minus, InputTrigger::Key(KeyCode::KeyA)),
                ]
            };
            for i in 0..4 {
                if desired[i] != self.stick_held[i] {
                    trigger_input(&mut battle.input, axis_triggers[i], desired[i]);
                    self.stick_held[i] = desired[i];
                }
            }
        }

        let forward_ok = match context {
            Some(ControlContext::Infantry | ControlContext::Jedi | ControlContext::Vehicle) =>
                desired[0] && !desired[1],
            Some(ControlContext::Starfighter) => !desired[1],
            None if flight_mode => desired[0],
            _ => false,
        };
        let want_sprint = stick_held && stick_outside && forward_ok && !infantry_firing;
        battle.input.set_touch_sprint((stick_held || infantry_firing).then_some(want_sprint));
        if TOUCH_SPRINT_ACTIVE.swap(want_sprint, Ordering::AcqRel) != want_sprint {
            log::debug!("Touch sprint/boost: {want_sprint}");
        }

        let mut primary_fired_this_frame = false;
        while let Some((code, down)) = self.queued_actions.pop_front() {
            match code {
                ACTION_FIRE_PRIMARY => {
                    let trig = if flight_mode {
                        first_or(&battle.input.device.flight.fire_primary, InputTrigger::Mouse(0))
                    } else {
                        first_or(&battle.input.device.ground.fire_primary, InputTrigger::Mouse(0))
                    };
                    if down && !self.fire_primary_held {
                        self.last_fire_pulse = Instant::now();
                        primary_fired_this_frame = true;
                    }
                    self.fire_primary_held = down;
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_FIRE_SECONDARY => {
                    self.fire_secondary_held = down;
                    let trig = if flight_mode {
                        first_or(&battle.input.device.flight.fire_secondary, InputTrigger::Mouse(2))
                    } else {
                        first_or(&battle.input.device.ground.fire_secondary, InputTrigger::Mouse(2))
                    };
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_JUMP => {
                    let trig = if flight_mode {
                        first_or(&battle.input.device.flight.takeoff, InputTrigger::Key(KeyCode::Space))
                    } else {
                        first_or(&battle.input.device.ground.jump, InputTrigger::Key(KeyCode::Space))
                    };
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_CROUCH => {
                    let trig = first_or(&battle.input.device.ground.crouch, InputTrigger::Key(KeyCode::KeyC));
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_PRONE => {
                    let trig = first_or(&battle.input.device.ground.prone, InputTrigger::Key(KeyCode::KeyX));
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_RELOAD => {
                    let trig = first_or(&battle.input.device.ground.reload, InputTrigger::Key(KeyCode::KeyR));
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_USE => {
                    let trig = if flight_mode {
                        first_or(&battle.input.device.flight.use_key, InputTrigger::Key(KeyCode::KeyE))
                    } else {
                        first_or(&battle.input.device.ground.use_key, InputTrigger::Key(KeyCode::KeyE))
                    };
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_NEXT_WEAPON => {
                    let trig = if flight_mode {
                        first_or(&battle.input.device.flight.next_primary, InputTrigger::Key(KeyCode::Digit1))
                    } else if swbf2 {
                        Some(InputTrigger::Key(KeyCode::Digit1))
                    } else {
                        first_or(&battle.input.device.ground.next_primary, InputTrigger::Key(KeyCode::KeyF))
                    };
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_NEXT_SECONDARY => {
                    let trig = if swbf2 {
                        Some(InputTrigger::Key(KeyCode::Digit2))
                    } else {
                        first_or(&battle.input.device.ground.next_secondary, InputTrigger::Key(KeyCode::KeyG))
                    };
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_BLOCK => {
                    trigger_input(&mut battle.input, Some(InputTrigger::Key(KeyCode::KeyF)), down);
                }
                ACTION_HERO_ACCEPT if down => {
                    battle.respond_hero_offer(true);
                    if let Ok(mut offer) = HERO_OFFER.lock() {
                        offer.clear();
                    }
                }
                ACTION_HERO_DECLINE if down => {
                    battle.respond_hero_offer(false);
                    if let Ok(mut offer) = HERO_OFFER.lock() {
                        offer.clear();
                    }
                }
                ACTION_ZOOM => {
                    let trig = first_or(&battle.input.device.ground.zoom, InputTrigger::Key(KeyCode::KeyZ));
                    trigger_input(&mut battle.input, trig, down);
                }
                ACTION_PAUSE => {
                    if down {
                        battle.handle_key("Escape", true, false, &mut self.settings);
                        battle.handle_key("Escape", false, false, &mut self.settings);
                    }
                }
                ACTION_SCOREBOARD => {
                    battle.handle_key("Tab", down, false, &mut self.settings);
                }
                ACTION_MAP if down && battle.map_touch_bounds().is_some() => battle.toggle_tactical_map(),
                ACTION_PERSPECTIVE => {
                    let trig = if flight_mode {
                        first_or(&battle.input.device.flight.perspective, InputTrigger::Key(KeyCode::KeyV))
                    } else if swbf2 {
                        Some(InputTrigger::Key(KeyCode::KeyV))
                    } else {
                        first_or(&battle.input.device.ground.perspective, InputTrigger::Key(KeyCode::KeyQ))
                    };
                    trigger_input(&mut battle.input, trig, down);
                }
                _ => {}
            }
        }

        // Repeat primary fire edges while held for semi-auto non-charging weapons (pistols),
        // but preserve continuous hold for charge/grenade launchers (`MaxPressedTime > 0`).
        let primary_charging = {
            let hud_input = &battle.scene.bridge.hud_model.input;
            let p0 = bfe_render::hud_model::WEAPONS;
            let p2 = p0 + 2 * HudWeapon::WORDS;
            hud_input[p0 + HudWeapon::CHARGING] != 0.0
                || hud_input[p0 + HudWeapon::MAX_PRESSED] > 0.0
                || hud_input[p2 + HudWeapon::CHARGING] != 0.0
                || hud_input[p2 + HudWeapon::MAX_PRESSED] > 0.0
        };
        if self.fire_primary_held
            && !primary_fired_this_frame
            && !primary_charging
            && self.last_fire_pulse.elapsed() >= Duration::from_millis(170)
        {
            self.last_fire_pulse = Instant::now();
            let trig = if flight_mode {
                first_or(&battle.input.device.flight.fire_primary, InputTrigger::Mouse(0))
            } else {
                first_or(&battle.input.device.ground.fire_primary, InputTrigger::Mouse(0))
            };
            trigger_input(&mut battle.input, trig, false);
            trigger_input(&mut battle.input, trig, true);
        }
    }

    fn step_frame(&mut self) {
        if self.paused || self.egl.as_ref().is_none_or(|e| !e.has_surface()) {
            return;
        }

        if self.egl.is_none() {
            return;
        }

        let now = Instant::now();
        let raw_dt = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;
        self.display.presented(raw_dt);
        let paced = matches!(self.state, EngineState::Battle(_) | EngineState::Shell);
        let dt = if paced {
            let Some(dt) = self.pacer.advance(raw_dt) else {
                return;
            };
            dt.clamp(0.0, 0.1)
        } else {
            raw_dt.clamp(0.0, 0.1)
        };

        self.flush_gameplay_touch();
        self.controller_frame(now);
        if self.shell.as_mut().is_some_and(|shell|
            std::mem::take(&mut shell.options_ctrl.touch_layout_requested)
        ) {
            PENDING_UI_REQUEST.store(UI_REQ_TOUCH_LAYOUT, Ordering::Release);
        }
        if self.shell.as_mut().is_some_and(|shell|
            std::mem::take(&mut shell.options_ctrl.touch_aim_requested)
        ) {
            PENDING_UI_REQUEST.store(UI_REQ_TOUCH_AIM, Ordering::Release);
        }

        let Some(egl) = &self.egl else { return };

        // First advance state without borrowing `egl` across `apply_*_transition`.
        enum StepOutcome {
            None,
            Shell(Option<ShellTransition>),
            LoadedBattle(Box<BattleController>),
            LoadingFailed { error: String, online: bool },
            BattleDone(BattleTransition),
        }

        let mut outcome = StepOutcome::None;

        match &mut self.state {
            EngineState::NoContent => {
                IN_GAMEPLAY.store(false, Ordering::Release);
                if let Some(shell) = &self.shell {
                    unsafe {
                        shell.core.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                        shell.core.gl.viewport(0, 0, self.width, self.height);
                        shell.core.gl.clear_color(0.03, 0.05, 0.09, 1.0);
                        shell.core.gl.clear(glow::COLOR_BUFFER_BIT);
                    }
                    let _ = egl.swap_buffers();
                }
            }
            EngineState::Shell => {
                IN_GAMEPLAY.store(false, Ordering::Release);
                if let Some(shell) = &mut self.shell {
                    let t = shell.step_and_draw(dt, &mut self.settings, &self.audio_router);
                    if let Some(ui) = &mut self.ui {
                        ui.sync_shell(shell, true);
                        let ui_t = ui.drain_actions(shell, &mut self.settings, &self.audio_router);
                        ui.update(false);
                        let fb = shell.canvas.framebuffer;
                        let sz = shell.size;
                        let render_res = if ui.modal_open() {
                            ui.render_pass(fb, sz, 1).and_then(|()| {
                                shell.apply_modal_blur();
                                ui.render_pass(fb, sz, 2)
                            })
                        } else {
                            ui.render(fb, sz)
                        };
                        if let Err(err) = render_res {
                            log::warn!("SlintHost shell render failed: {err}");
                        }
                        shell.core.state.reset();
                        outcome = StepOutcome::Shell(t.or(ui_t));
                    } else {
                        shell.canvas.show();
                        outcome = StepOutcome::Shell(t);
                    }
                    let _ = egl.swap_buffers();
                }
            }
            EngineState::BattleLoading { target, work } => {
                IN_GAMEPLAY.store(false, Ordering::Release);
                let root = self
                    .shell
                    .as_ref()
                    .and_then(|s| s.content_dir.clone())
                    .unwrap_or_else(|| self.settings.paths.content_root.clone());
                let size = self.shell.as_ref().map_or([self.width, self.height], |s| s.size);
                let server_target = self
                    .shell
                    .as_ref()
                    .and_then(|s| s.browser.server_target().map(str::to_owned));
                let loader = egl.proc_loader();
                let gl_factory = move || unsafe {
                    glow::Context::from_loader_function_cstr(|name| loader(name))
                };

                let pace = Pace {
                    interval: self.display.interval(),
                    due: self
                        .shell
                        .as_ref()
                        .is_some_and(|shell| shell.battle_loading_complete()),
                    drawn: self.loading_drawn,
                    left: self
                        .shell
                        .as_ref()
                        .map_or(f64::INFINITY, |shell| shell.battle_loading_left()),
                };

                match work.advance(
                    &root,
                    target,
                    size,
                    &self.settings,
                    Arc::clone(&self.audio_router),
                    &server_target,
                    false,
                    pace,
                    gl_factory,
                ) {
                    Ok(()) => {
                        let drawing = Instant::now();
                        if let Some(shell) = &mut self.shell {
                            if let Some((family, map)) = work.map.take() {
                                match family {
                                    bfe_family::GameFamily::Swbf1 => {
                                        shell.retarget_map_loading(&map);
                                    }
                                    bfe_family::GameFamily::Swbf2 => {
                                        let _ = shell.prepare_family_loading(
                                            family,
                                            &map,
                                            &self.audio_router,
                                        );
                                    }
                                }
                            }
                            shell.draw_battle_loading(dt);
                            shell.canvas.show();
                            match work.handover(shell.battle_loading_complete(), &self.audio_router)
                            {
                                Some(Handover::Battle(battle)) => {
                                    outcome = StepOutcome::LoadedBattle(battle);
                                }
                                Some(Handover::SitOut(_, _)) => {
                                    outcome = StepOutcome::LoadingFailed {
                                        error: "This server battle uses game data not loaded on this device.".into(),
                                        online: matches!(target, BattleLoadTarget::Online { .. }),
                                    };
                                }
                                None => {}
                            }
                        }
                        self.loading_drawn = drawing.elapsed().as_secs_f64();
                        let _ = egl.swap_buffers();
                    }
                    Err(err) => {
                        let online = matches!(target, BattleLoadTarget::Online { .. });
                        outcome = StepOutcome::LoadingFailed { error: err, online };
                    }
                }
            }
            EngineState::Battle(battle) => {
                match battle.step_and_draw(dt, true, false, &mut self.settings, &self.audio_router)
                {
                    Ok(Some(tr)) => {
                        outcome = StepOutcome::BattleDone(tr);
                    }
                    Ok(None) => {
                        sync_battle_options(
                            battle,
                            &mut self.shell,
                            &mut self.ui,
                            &self.settings,
                        );
                        if let Some(kind) = self
                            .shell
                            .as_mut()
                            .and_then(|s| s.speaker_request.take())
                        {
                            self.audio_router.speaker_test(Some(&kind));
                        } else if !battle.options_open && self.audio_router.testing() {
                            self.audio_router.speaker_test(None);
                        }

                        if let Some(ui) = &mut self.ui {
                            ui.sync_battle(battle);
                            ui.drain_battle_actions(battle, &mut self.settings);
                            ui.update(true);
                        }

                        let in_gameplay = !battle.is_overlay_open()
                            && !battle.options_open
                            && !self
                                .ui
                                .as_ref()
                                .is_some_and(|u| u.battle_overlay_visible());
                        let context = battle.input.context().unwrap_or_else(|| battle.controller_context());
                        // These IDs follow TouchSeat in the Android host.
                        let touch_context = match context {
                            ControlContext::Infantry => 0,
                            ControlContext::Jedi => 1,
                            ControlContext::Vehicle | ControlContext::Turret => 2,
                            ControlContext::Starfighter => 3,
                        };
                        TOUCH_CONTEXT.store(touch_context, Ordering::Release);
                        if let Ok(mut bounds) = MAP_TOUCH_BOUNDS.lock() {
                            *bounds = if in_gameplay { battle.map_touch_bounds() } else { None };
                        }
                        IN_GAMEPLAY.store(in_gameplay, Ordering::Release);
                        if let Ok(mut offer) = HERO_OFFER.lock() {
                            *offer = if in_gameplay {
                                battle
                                    .active_hero_offer()
                                    .map(|(hero, secs)| format!("{hero}|{secs}"))
                                    .unwrap_or_default()
                            } else {
                                String::new()
                            };
                        }

                        let fb = battle.scene.canvas.framebuffer;
                        let sz = battle.size;
                        let two_pass = self
                            .ui
                            .as_ref()
                            .is_some_and(|u| u.battle_modal_open());
                        if !two_pass {
                            battle.pause_page.modal = None;
                        }
                        if battle.scene.direct {
                            let _ = battle
                                .scene
                                .resolution_presented(battle.pause_menu.is_open);
                            let _ = egl.swap_buffers();
                        } else if two_pass {
                            if let Some(ui) = &self.ui {
                                let key = battle.pause_page.kept.clone();
                                if key.is_some() && battle.pause_page.modal == key {
                                    battle
                                        .pause_page
                                        .blur
                                        .show_blurred(&battle.scene.bridge.r.core.gl, fb);
                                } else {
                                    let _ = ui.render_pass(fb, sz, 1);
                                    battle.pause_page.blur.apply(
                                        &battle.scene.bridge.r.core.gl,
                                        fb,
                                        4.0,
                                    );
                                    battle.pause_page.modal = key;
                                }
                                battle.scene.bridge.r.core.state.reset();
                                let _ = ui.render_pass(fb, sz, 2);
                            }
                            let _ = battle
                                .scene
                                .resolution_presented(battle.pause_menu.is_open);
                            let _ = egl.swap_buffers();
                        } else if self
                            .ui
                            .as_ref()
                            .is_some_and(|u| u.battle_overlay_visible())
                        {
                            if let Some(ui) = &self.ui {
                                let _ = ui.render(fb, sz);
                            }
                            battle.scene.bridge.r.core.state.reset();
                            let _ = battle
                                .scene
                                .resolution_presented(battle.pause_menu.is_open);
                            let _ = egl.swap_buffers();
                        } else {
                            battle.scene.canvas.show();
                            let _ = battle
                                .scene
                                .resolution_presented(battle.pause_menu.is_open);
                            let _ = egl.swap_buffers();
                        }
                    }
                    Err(err) => {
                        set_last_error(format!("BattleController::step_and_draw failed: {err}"));
                        outcome = StepOutcome::BattleDone(BattleTransition::QuitToMainMenu);
                    }
                }
            }
        }

        if !matches!(self.state, EngineState::Battle(_)) {
            if let Ok(mut offer) = HERO_OFFER.lock() {
                if !offer.is_empty() {
                    offer.clear();
                }
            }
        }

        match outcome {
            StepOutcome::None => {}
            StepOutcome::Shell(t) => self.apply_shell_transition(t),
            StepOutcome::LoadedBattle(mut battle) => {
                if let Some(egl) = &self.egl {
                    if let Err(err) = battle.resize(
                        [self.width, self.height],
                        self.slint_scale as f64,
                        || egl.make_glow(),
                    ) {
                        log::warn!("Initial BattleController::resize failed: {err}");
                    }
                }
                let map = battle.map_id().to_string();
                log::info!("Battle ready on map={map}");
                set_status_label(&format!("Battle:{map}"));
                self.state = EngineState::Battle(battle);
                self.reset_pacer();
                clear_last_error();
            }
            StepOutcome::LoadingFailed { error, online } => {
                log::error!("Battle admission failed: {error}");
                set_last_error(format!("ADMISSION FAILED: {error}"));
                let content_dir = self
                    .shell
                    .as_ref()
                    .and_then(|s| s.content_dir.clone())
                    .unwrap_or_else(|| self.settings.paths.content_root.clone());
                self.restore_shell_audio(&content_dir);
                if let Some(shell) = &mut self.shell {
                    if online {
                        shell.app.push_screen(ScreenId::Multiplayer);
                    } else {
                        shell.app.stack = vec![ScreenId::Main];
                    }
                    shell.app.popup = Some(PopupState::Notice {
                        message: format!("ADMISSION FAILED: {error}"),
                    });
                    shell.app.rebuild_cached_rows();
                }
                if let Some(ui) = &mut self.ui {
                    ui.set_shell_visible(true);
                }
                self.state = EngineState::Shell;
                self.reset_pacer();
                set_status_label("Menu");
            }
            StepOutcome::BattleDone(tr) => self.apply_battle_transition(tr),
        }

        self.fps_frames += 1;
        let window_elapsed = self.fps_window_start.elapsed().as_secs_f32();
        if window_elapsed >= 0.5 {
            let fps = self.fps_frames as f32 / window_elapsed;
            self.fps_frames = 0;
            self.fps_window_start = Instant::now();
            if let Ok(mut t) = telemetry().lock() {
                t.fps = fps;
            }
        }
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(s) = payload.downcast_ref::<&'static str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "unknown panic"
    }
}

fn ensure_render_thread(files_dir: PathBuf) -> Sender<RenderCommand> {
    let mut host = host_state().lock().unwrap_or_else(|e| e.into_inner());
    host.files_dir = Some(files_dir.clone());
    if host
        ._render_thread
        .as_ref()
        .is_some_and(|handle| handle.is_finished())
    {
        log::warn!("Previous bfe-render thread exited; respawning render thread");
        host.render_tx = None;
        if let Some(handle) = host._render_thread.take() {
            let _ = handle.join();
        }
    }
    if let Some(tx) = &host.render_tx {
        return tx.clone();
    }
    let (tx, rx) = mpsc::channel::<RenderCommand>();
    let handle = thread::Builder::new()
        .name("bfe-render".into())
        // Battle initialization can exceed the default stack in less optimized builds.
        .stack_size(8 * 1024 * 1024)
        .spawn(move || render_thread_main(files_dir, rx))
        .expect("spawn bfe-render thread");
    host.render_tx = Some(tx.clone());
    host._render_thread = Some(handle);
    tx
}

fn render_thread_main(files_dir: PathBuf, rx: Receiver<RenderCommand>) {
    let mut runtime = RenderRuntime::new(files_dir);
    loop {
        let should_sleep_block =
            runtime.paused || runtime.egl.as_ref().is_none_or(|e| !e.has_surface());

        if should_sleep_block {
            let Ok(cmd) = rx.recv() else { break };
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                handle_command(&mut runtime, cmd);
            })) {
                let msg = panic_text(&*payload);
                log::error!("Recovered panic in bfe-render command: {msg}");
                set_last_error(format!("Recovered render command panic: {msg}"));
            }
            while let Ok(cmd) = rx.try_recv() {
                if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    handle_command(&mut runtime, cmd);
                })) {
                    let msg = panic_text(&*payload);
                    log::error!("Recovered panic in bfe-render command: {msg}");
                    set_last_error(format!("Recovered render command panic: {msg}"));
                }
            }
        } else {
            while let Ok(cmd) = rx.try_recv() {
                if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    handle_command(&mut runtime, cmd);
                })) {
                    let msg = panic_text(&*payload);
                    log::error!("Recovered panic in bfe-render command: {msg}");
                    set_last_error(format!("Recovered render command panic: {msg}"));
                }
            }
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                runtime.step_frame();
            })) {
                let msg = panic_text(&*payload);
                log::error!("Recovered panic in bfe-render step_frame: {msg}");
                set_last_error(format!("Recovered render frame panic: {msg}"));
                runtime.state = EngineState::Shell;
            }
            let wait = runtime.pacer.wait();
            if wait > 0.0005 {
                thread::sleep(Duration::from_secs_f64(wait.min(0.016)));
            }
        }
    }
}

fn handle_command(runtime: &mut RenderRuntime, cmd: RenderCommand) {
    match cmd {
        RenderCommand::SurfaceCreated {
            window,
            width,
            height,
            density,
        } => {
            runtime.init_or_recreate_surface(window.0, width, height, density);
        }
        RenderCommand::SurfaceChanged {
            width,
            height,
            density,
        } => {
            if width > 0 && height > 0 {
                runtime.width = width;
                runtime.height = height;
                runtime.density = if density > 0.0 { density } else { 1.0 };
                runtime.slint_scale = slint_scale_for(width, height, runtime.density);
                if runtime.egl.as_ref().is_some_and(|e| e.has_surface()) {
                    runtime.resize_hosts();
                }
            }
        }
        RenderCommand::SurfaceDestroyed(ack) => {
            runtime.detach_controller();
            if let Some(egl) = &mut runtime.egl {
                unsafe {
                    egl.destroy_surface();
                }
            }
            let _ = ack.send(());
        }
        RenderCommand::Pause => {
            runtime.detach_controller();
            runtime.paused = true;
            PAUSED_FLAG.store(true, Ordering::Release);
            IN_GAMEPLAY.store(false, Ordering::Release);
            if let Ok(mut offer) = HERO_OFFER.lock() {
                offer.clear();
            }
            runtime.stick_held = [false; 4];
            TOUCH_SPRINT_ACTIVE.store(false, Ordering::Release);
            runtime.fire_primary_held = false;
            runtime.fire_secondary_held = false;
            runtime.queued_actions.clear();
            if let Ok(mut touch) = touch_input().lock() {
                *touch = SharedTouchInput::default();
            }
            if let EngineState::Battle(battle) = &mut runtime.state {
                battle.input.clear();
                if !battle.is_overlay_open() {
                    battle.pause_menu.open("pause", battle.height);
                }
            }
            if let Some(audio) = &mut runtime.audio {
                audio.pause();
            }
            log::info!("Engine paused");
        }
        RenderCommand::Resume => {
            runtime.paused = false;
            PAUSED_FLAG.store(false, Ordering::Release);
            runtime.last_frame = Instant::now();
            runtime.pacer.reset();
            if let Some(audio) = &mut runtime.audio {
                audio.resume();
            }
            log::info!("Engine resumed");
        }
        RenderCommand::ControllerAttached { name, vendor } => {
            runtime.detach_controller();
            log::info!("Android controller input: {name}");
            runtime.controller.attach(vendor, name);
        }
        RenderCommand::ControllerDetached => runtime.detach_controller(),
        RenderCommand::ControllerAxes(axes) => runtime.controller.axes(axes),
        RenderCommand::ControllerButton(key, down) => runtime.controller_button(key, down),
        RenderCommand::TouchUi { action, x_px, y_px } => {
            runtime.handle_touch_ui(action, x_px, y_px);
        }
        RenderCommand::GameplayAction { action_code, down } => {
            runtime.queued_actions.push_back((action_code, down));
        }
        RenderCommand::BackPressed(reply) => {
            let handled = runtime.handle_back_pressed();
            let _ = reply.send(handled);
        }
        RenderCommand::LoadContent(dir) => {
            runtime.load_content_dir(dir);
        }
    }
}

fn jstring_to_string(env: &mut JNIEnv, s: &JString) -> Option<String> {
    env.get_string(s).ok().map(Into::into)
}

fn make_jstring(env: &mut JNIEnv, text: &str) -> jstring {
    env.new_string(text)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeInit(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
) -> jstring {
    init_logging_and_panic_hook();
    PENDING_UI_REQUEST.store(UI_REQ_NONE, Ordering::Release);
    PAUSED_FLAG.store(false, Ordering::Release);
    IN_GAMEPLAY.store(false, Ordering::Release);
    TOUCH_CONTEXT.store(0, Ordering::Release);
    if let Ok(mut offer) = HERO_OFFER.lock() {
        offer.clear();
    }
    let Some(dir_str) = jstring_to_string(&mut env, &files_dir) else {
        return make_jstring(&mut env, "ERR: invalid filesDir string");
    };
    let dir = PathBuf::from(dir_str);
    let _ = ensure_render_thread(dir.clone());
    let _ = clean_interrupted_imports(&dir.join("content"));
    let discovered = discover_android_content(&dir, None);
    let has_content = discovered.is_some();
    if has_content {
        set_active_content_dir(discovered);
    }
    CONTENT_READY.store(has_content, Ordering::Release);
    log::info!(
        "nativeInit ready: files_dir={}, has_content={has_content}",
        dir.display()
    );
    make_jstring(
        &mut env,
        if has_content {
            "OK: content ready"
        } else {
            "OK: awaiting .bfepack"
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeImportPack(
    mut env: JNIEnv,
    _class: JClass,
    pack_path: JString,
    dest_dir: JString,
) -> jstring {
    init_logging_and_panic_hook();
    let Some(pack) = jstring_to_string(&mut env, &pack_path) else {
        return make_jstring(&mut env, "ERR: invalid packPath");
    };
    let Some(dest) = jstring_to_string(&mut env, &dest_dir) else {
        return make_jstring(&mut env, "ERR: invalid destDir");
    };
    let dest_path = PathBuf::from(&dest);
    let started = Instant::now();
    let mut import_log = dest_path.parent().and_then(|files_dir| {
        match std::fs::OpenOptions::new().create(true).append(true).open(files_dir.join("import.log")) {
            Ok(file) => Some(file),
            Err(err) => {
                log::warn!("Cannot open import log: {err}");
                None
            }
        }
    });
    let mut record = |message: &str| {
        if let Some(file) = &mut import_log {
            if let Err(err) = writeln!(file, "+{:.3}s {message}", started.elapsed().as_secs_f64()) {
                log::warn!("Cannot write import log: {err}");
                import_log = None;
            }
        }
    };
    if let Err(err) = std::fs::create_dir_all(&dest_path) {
        let message = format!("ERR: cannot create content directory: {err}");
        record(&message);
        return make_jstring(&mut env, &message);
    }
    let removed = clean_interrupted_imports(&dest_path);
    if removed > 0 {
        record(&format!("Removed {removed} interrupted import(s)"));
    }
    let current = host_state()
        .lock()
        .ok()
        .and_then(|h| {
            h.active_content_dir
                .clone()
                .or_else(|| h.files_dir.as_deref().and_then(|f| discover_android_content(f, None)))
        })
        .filter(|p| has_prepared_content(p))
        .or_else(|| {
            dest_path
                .parent()
                .and_then(|files_dir| discover_android_content(files_dir, None))
                .filter(|p| has_prepared_content(p))
        });
    log::info!(
        "Importing .bfepack {} -> {} (current={})",
        pack,
        dest,
        current
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<none>".to_string())
    );
    record("Checking .bfepack and existing content");
    let mut last_phase = String::new();
    let mut last_game = None;
    let mut last_bytes = 0u64;
    match import_pack_with_progress(
        Path::new(&pack),
        &dest_path,
        current.as_deref(),
        None,
        |report: &PackReport| {
            let phase_changed = report.phase != last_phase || last_game != Some(report.game);
            if phase_changed
                || (report.total > 0
                    && report.done > last_bytes
                    && (report.done >= report.total
                        || report.done.saturating_sub(last_bytes) >= 16 * 1024 * 1024))
            {
                last_phase.clear();
                last_phase.push_str(report.phase);
                last_game = Some(report.game);
                last_bytes = report.done;
                let message = format!(
                    "Import [{}][{}] {}: {}/{}",
                    report.game.as_str(),
                    report.phase,
                    report.file,
                    report.done,
                    report.total
                );
                log::info!("{message}");
                record(&message);
            }
            Ok(())
        },
    ) {
        Ok(summary) => {
            let total_files: usize = summary.games.iter().map(|g| g.files).sum();
            let total_bytes: u64 = summary.games.iter().map(|g| g.bytes).sum();
            let total_maps: usize = summary.games.iter().map(|g| g.maps.len()).sum();
            let imported_names: Vec<&str> =
                summary.games.iter().map(|g| g.family.title()).collect();
            let kept_names: Vec<&str> = summary.kept.iter().map(|f| f.title()).collect();
            let kept_note = if kept_names.is_empty() {
                String::new()
            } else {
                format!(", kept: {}", kept_names.join(" + "))
            };
            let msg = format!(
                "OK: imported {} ({} files, {:.1} MiB, {} maps{}) to {}",
                imported_names.join(" + "),
                total_files,
                total_bytes as f64 / (1024.0 * 1024.0),
                total_maps,
                kept_note,
                summary.content_dir.display()
            );
            log::info!("{msg}");
            record(&msg);
            set_active_content_dir(Some(summary.content_dir.clone()));
            if let Some(tx) = host_state().lock().ok().and_then(|h| h.render_tx.clone()) {
                let _ = tx.send(RenderCommand::LoadContent(summary.content_dir));
            }
            make_jstring(&mut env, &msg)
        }
        Err(err) => {
            record(&format!("ERR: {err}"));
            set_last_error(format!("Pack import failed: {err}"));
            make_jstring(&mut env, &format!("ERR: {err}"))
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeSurfaceCreated(
    env: JNIEnv,
    _class: JClass,
    surface: JObject,
    width: jint,
    height: jint,
    density: jfloat,
) {
    init_logging_and_panic_hook();
    #[cfg(target_os = "android")]
    {
        let window = unsafe {
            ndk_sys::ANativeWindow_fromSurface(env.get_raw().cast(), surface.as_raw().cast())
        };
        if window.is_null() {
            set_last_error("ANativeWindow_fromSurface returned null");
            return;
        }
        let tx = {
            let mut host = host_state().lock().unwrap_or_else(|e| e.into_inner());
            if host
                ._render_thread
                .as_ref()
                .is_some_and(|handle| handle.is_finished())
            {
                host.render_tx = None;
                host._render_thread = None;
            }
            let files_dir = host.files_dir.clone();
            let existing = host.render_tx.clone();
            drop(host);
            existing.or_else(|| files_dir.map(ensure_render_thread))
        };
        if let Some(tx) = tx {
            let _ = tx.send(RenderCommand::SurfaceCreated {
                window: SendWindow(window),
                width,
                height,
                density,
            });
        } else {
            unsafe { ndk_sys::ANativeWindow_release(window) };
            set_last_error("nativeSurfaceCreated called before nativeInit");
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (env, surface, width, height, density);
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeSurfaceChanged(
    _env: JNIEnv,
    _class: JClass,
    width: jint,
    height: jint,
    density: jfloat,
) {
    if let Some(tx) = host_state().lock().ok().and_then(|h| h.render_tx.clone()) {
        let _ = tx.send(RenderCommand::SurfaceChanged {
            width,
            height,
            density,
        });
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeSurfaceDestroyed(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(tx) = host_state().lock().unwrap_or_else(|e| e.into_inner()).render_tx.clone() {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if tx.send(RenderCommand::SurfaceDestroyed(ack_tx)).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_millis(1000));
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeOnPause(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(tx) = host_state().lock().ok().and_then(|h| h.render_tx.clone()) {
        let _ = tx.send(RenderCommand::Pause);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeOnResume(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(tx) = host_state().lock().ok().and_then(|h| h.render_tx.clone()) {
        let _ = tx.send(RenderCommand::Resume);
    }
}

fn post_controller(command: RenderCommand) {
    if let Some(tx) = host_state().lock().ok().and_then(|host| host.render_tx.clone()) {
        let _ = tx.send(command);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeControllerAttached(
    mut env: JNIEnv, _class: JClass, name: JString, vendor: jint,
) {
    if let Some(name) = jstring_to_string(&mut env, &name) {
        let vendor = u16::try_from(vendor).ok().filter(|&id| id != 0);
        post_controller(RenderCommand::ControllerAttached { name, vendor });
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeControllerDetached(
    _env: JNIEnv, _class: JClass,
) {
    post_controller(RenderCommand::ControllerDetached);
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeControllerAxes(
    _env: JNIEnv, _class: JClass, lx: jfloat, ly: jfloat, rx: jfloat, ry: jfloat,
) {
    post_controller(RenderCommand::ControllerAxes([lx, ly, rx, ry]));
}

// These are the normalized button IDs sent by ControllerInput.kt.
const CONTROLLER_KEYS: [PadKey; 16] = [
    PadKey::South, PadKey::East, PadKey::West, PadKey::North,
    PadKey::Back, PadKey::Start, PadKey::Lb, PadKey::Rb,
    PadKey::Lt, PadKey::Rt, PadKey::Ls, PadKey::Rs,
    PadKey::Up, PadKey::Down, PadKey::Left, PadKey::Right,
];

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeControllerButton(
    _env: JNIEnv, _class: JClass, button: jint, down: jboolean,
) {
    if let Some(&key) = CONTROLLER_KEYS.get(button as usize) {
        post_controller(RenderCommand::ControllerButton(key, down != JNI_FALSE));
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeTouchUi(
    _env: JNIEnv,
    _class: JClass,
    action: jint,
    x: jfloat,
    y: jfloat,
) {
    if let Some(tx) = host_state().lock().ok().and_then(|h| h.render_tx.clone()) {
        let _ = tx.send(RenderCommand::TouchUi {
            action,
            x_px: x,
            y_px: y,
        });
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeBackPressed(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    if PAUSED_FLAG.load(Ordering::Acquire) {
        return JNI_FALSE;
    }
    let Some(tx) = host_state().lock().ok().and_then(|h| h.render_tx.clone()) else {
        return JNI_FALSE;
    };
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if tx.send(RenderCommand::BackPressed(reply_tx)).is_err() {
        return JNI_FALSE;
    }
    if reply_rx.recv_timeout(Duration::from_millis(150)).unwrap_or(false) {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeGameplayMove(
    _env: JNIEnv,
    _class: JClass,
    move_x: jfloat,
    move_y: jfloat,
    stick_held: jboolean,
    stick_outside: jboolean,
) {
    if let Ok(mut t) = touch_input().lock() {
        t.move_x = move_x.clamp(-1.0, 1.0);
        t.move_y = move_y.clamp(-1.0, 1.0);
        t.stick_held = stick_held != JNI_FALSE;
        t.stick_outside = stick_outside != JNI_FALSE;
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeIsTouchSprinting(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    if TOUCH_SPRINT_ACTIVE.load(Ordering::Acquire) { JNI_TRUE } else { JNI_FALSE }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeSetTouchAimAssist(
    _env: JNIEnv,
    _class: JClass,
    enabled: jboolean,
) {
    TOUCH_AIM_ASSIST.store(enabled != JNI_FALSE, Ordering::Release);
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeGameplayLook(
    _env: JNIEnv,
    _class: JClass,
    dx: jfloat,
    dy: jfloat,
) {
    if let Ok(mut t) = touch_input().lock() {
        t.look_dx += dx;
        t.look_dy += dy;
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeGameplayAction(
    _env: JNIEnv,
    _class: JClass,
    action_code: jint,
    down: jboolean,
) {
    if let Some(tx) = host_state().lock().ok().and_then(|h| h.render_tx.clone()) {
        let _ = tx.send(RenderCommand::GameplayAction {
            action_code,
            down: down != JNI_FALSE,
        });
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeIsMapTouch(
    _env: JNIEnv,
    _class: JClass,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    let inside = IN_GAMEPLAY.load(Ordering::Acquire)
        && MAP_TOUCH_BOUNDS.lock().ok().and_then(|bounds| *bounds).is_some_and(|[l, t, r, b]| {
            (l..=r).contains(&x) && (t..=b).contains(&y)
        });
    if inside { JNI_TRUE } else { JNI_FALSE }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeIsInGameplay(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    if IN_GAMEPLAY.load(Ordering::Acquire) {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeTouchContext(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    jint::from(TOUCH_CONTEXT.load(Ordering::Acquire))
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeGetHeroOffer(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let text = HERO_OFFER.lock().map(|t| t.clone()).unwrap_or_default();
    env.new_string(text).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeIsContentReady(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    if CONTENT_READY.load(Ordering::Acquire) {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativePollUiRequest(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    PENDING_UI_REQUEST.swap(UI_REQ_NONE, Ordering::AcqRel) as jint
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_rust_BfeNative_nativeGetStatus(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    let text = if let Ok(t) = telemetry().lock() {
        let mode = if IN_GAMEPLAY.load(Ordering::Acquire) {
            "Gameplay"
        } else if CONTENT_READY.load(Ordering::Acquire) {
            &t.state_label
        } else {
            "Awaiting .bfepack"
        };
        let err_part = t
            .last_error
            .as_deref()
            .map(|e| format!(" | ERR: {e}"))
            .unwrap_or_default();
        if t.gl_renderer.is_empty() {
            format!("Rust Engine: {mode}{err_part}")
        } else {
            format!(
                "{} | {} | {:.1} FPS | {}{}",
                t.gl_version, t.gl_renderer, t.fps, mode, err_part
            )
        }
    } else {
        "Rust Engine".to_string()
    };
    make_jstring(&mut env, &text)
}
