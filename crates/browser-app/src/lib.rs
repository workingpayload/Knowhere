mod browse;
mod commands;
mod data;
mod downloads;
mod engine;
mod find;
mod glass;
mod hang;
mod keys;
mod library;
mod menus;
mod pages;
mod palette;
mod panel;
mod permissions;
mod shield;
mod sleep;
mod start;
mod suggest;
mod system;
mod tabbar;
mod theme;
mod toolbar;
mod ui;
mod update;
mod upgrade;
use browser_core::{Destination, Navigation, TabId, Tabs};
use browser_storage::{
    Preferences, SessionWriter, adopt, finish_clear, load_session, profile_folder,
};
use cef::*;
use std::{cell::RefCell, collections::HashMap, path::PathBuf};

// Only CEF UI-thread callbacks touch this single window's state. Release
// RefCell guards before calling CEF, which may invoke callbacks synchronously.
struct Session {
    prefs: Preferences,
    navigation: Navigation,
    tabs: Tabs,
    views: HashMap<TabId, BrowserView>,
    icons: HashMap<TabId, Image>,
    /// Recent icons by page address, memory only.
    past_icons: HashMap<TabId, Vec<(String, Image)>>,
    regular: Option<RequestContext>,
    private: Option<RequestContext>,
    private_pending: Option<RequestContext>,
    live: usize,
    window: Option<Window>,
    profile: PathBuf,
    /// The folder of the first profile, which contains the others.
    base: PathBuf,
    /// None for the first profile.
    name: Option<String>,
    /// Pages cannot read canvases or use 3D graphics until the browser ends.
    limited: bool,
    writer: Option<SessionWriter>,
    recovered: bool,
    save_failed: bool,
    closing: bool,
    /// All browsing data is deleted after this shutdown.
    wiping: bool,
    /// This version is installed after this shutdown.
    updating: Option<browser_update::Release>,
    /// A page asked the user whether to stay while the window was closing.
    prompted: bool,
    /// The addresses of the start page, see `start_page`.
    start: [String; 4],
    opened: bool,
    /// The window waits for the profile and the filter rules.
    context_ready: bool,
    filters_ready: bool,
    filter_settings: Option<browser_privacy::Settings>,
}
/// Save after a user command or navigation. CEF does not report a declined
/// leave prompt, so activity after one means that the window stays open.
fn checkpoint() {
    state(|s| {
        if s.prompted {
            s.prompted = false;
            s.closing = false;
            s.updating = None;
        }
        if !s.closing
            && let Some(writer) = &s.writer
        {
            s.save_failed = !writer.checkpoint(s.tabs.snapshot());
        }
    });
}
thread_local! {
    static SESSION: RefCell<Option<Session>> = const {RefCell::new(None)};
}
/// Starts the browser with another profile.
const PROFILE: &str = "--profile=";

fn running() -> bool {
    SESSION.with_borrow(|s| s.is_some())
}
fn state<T>(f: impl FnOnce(&mut Session) -> T) -> T {
    SESSION.with_borrow_mut(|s| f(s.as_mut().expect("CEF UI session")))
}
fn start_page(private: bool) -> String {
    state(|s| s.start[usize::from(private) * 2 + usize::from(s.prefs.vertical_tabs)].clone())
}
fn destination(dest: &Destination, private: bool) -> String {
    match dest {
        Destination::StartPage => start_page(private),
        Destination::Web(url) => url.as_str().to_owned(),
    }
}

wrap_app! {
    struct Application;
    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            // Silent retries of a failed page would clear its error state and
            // the offer to continue without encryption.
            if let Some(line) = command_line {
                line.append_switch(Some(&CefString::from("disable-auto-reload")));
                // Without the preview, printing waits for a system dialog that
                // never opens. The tab then freezes and the browser cannot end.
                line.append_switch(Some(&CefString::from("enable-print-preview")));
                // A window that opens behind another one may otherwise stay
                // empty and ignore the keyboard after it comes to the front.
                let name = CefString::from("disable-features");
                let mut off = CefString::from(&line.switch_value(Some(&name))).to_string();
                if !off.is_empty() {
                    off.push(',');
                }
                off.push_str("CalculateNativeWinOcclusion");
                if state(|s| s.limited) {
                    // WebGPU has no switch of its own and names the graphics
                    // card too.
                    off.push_str(",WebGPU,WebGPUService");
                    for name in ["disable-reading-from-canvas", "disable-3d-apis"] {
                        line.append_switch(Some(&CefString::from(name)));
                    }
                }
                // Test permissions without the real camera and microphone, and
                // with a port of the fixture that counts as the internet.
                let invented = cfg!(debug_assertions)
                    && std::env::var_os("KNOWHERE_TEST_PERMISSIONS").is_some();
                if invented {
                    // With it the invented camera gives no picture and ends
                    // after ten seconds, in Edge too.
                    off.push_str(",MediaFoundationD3D11VideoCapture");
                }
                line.append_switch_with_value(Some(&name), Some(&CefString::from(off.as_str())));
                if invented {
                    let name = CefString::from("use-fake-device-for-media-stream");
                    line.append_switch(Some(&name));
                    let name = CefString::from("ip-address-space-overrides");
                    let value = CefString::from("127.0.0.1:18562=public");
                    line.append_switch_with_value(Some(&name), Some(&value));
                }
                // Test other display scales without changing the display.
                if cfg!(debug_assertions)
                    && let Ok(scale) = std::env::var("KNOWHERE_TEST_SCALE")
                    && scale.parse().is_ok_and(|s: f32| (0.5..=4.0).contains(&s))
                {
                    line.append_switch_with_value(
                        Some(&CefString::from("force-device-scale-factor")),
                        Some(&CefString::from(scale.as_str())),
                    );
                }
            }
        }
        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(Startup::new())
        }
    }
}
wrap_browser_process_handler! {
    struct Startup;
    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            let start = [(false, false), (false, true), (true, false), (true, true)];
            let start = start.map(|(private, side)| {
                let html = start::html(private, side);
                format!(
                    "data:text/html;charset=utf-8;base64,{}",
                    CefString::from(&base64_encode(Some(html.as_bytes())))
                )
            });
            state(|s| s.start = start);
            // CEF holds the profile's single-instance lock by now, so a second
            // launch can never overwrite the running session.
            let (dir, snapshot) = state(|s| (s.profile.clone(), s.tabs.snapshot()));
            let Ok(writer) = SessionWriter::start(dir.clone(), snapshot) else {
                return ui::post(ui::Cmd::Quit);
            };
            state(|s| s.writer = Some(writer));
            if !library::start(dir.clone()) {
                return ui::post(ui::Cmd::Quit);
            }
            let filters = state(|s| s.filter_settings.take()).unwrap_or_default();
            if !shield::start(&dir, filters) {
                return ui::post(ui::Cmd::Quit);
            }
            data::apply_dns();
            let path = dir.join("CEF").join("Regular");
            let context = path.to_str().and_then(|path| {
                request_context_create_context(
                    Some(&RequestContextSettings {
                        cache_path: CefString::from(path),
                        ..Default::default()
                    }),
                    Some(&mut ContextReady::new(false)),
                )
            });
            if context.is_none() {
                return ui::post(ui::Cmd::Quit);
            }
            state(|s| s.regular = context);
        }
        fn on_already_running_app_relaunch(
            &self,
            _command_line: Option<&mut CommandLine>,
            _directory: Option<&CefString>,
        ) -> i32 {
            // The default opens a Chrome window without this client's checks.
            ui::post(ui::Cmd::Raise);
            1
        }
    }
}
wrap_request_context_handler! {
    struct ContextReady { private: bool }
    impl RequestContextHandler {
        fn on_request_context_initialized(&self, context: Option<&mut RequestContext>) {
            if let Some(context) = &context {
                data::protect(context, self.private);
                theme::apply(context);
            }
            if self.private {
                let context = context.cloned();
                state(|s| {
                    s.private_pending = None;
                    s.private = context;
                });
                ui::post(ui::Cmd::Show);
            } else {
                ui::post(ui::Cmd::Start);
            }
        }
        // Service and shared workers have no browser of their own.
        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _is_navigation: i32,
            _is_download: i32,
            request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            shield::resource_handler(None, self.private, request_initiator)
        }
    }
}
/// The context for a new view, or None while a private one is initializing.
/// An empty cache path makes private data memory-only.
fn context(private: bool) -> Option<RequestContext> {
    if !private {
        return state(|s| s.regular.clone());
    }
    let (ready, pending) = state(|s| (s.private.clone(), s.private_pending.is_some()));
    if ready.is_some() || pending {
        return ready;
    }
    let created = request_context_create_context(
        Some(&RequestContextSettings::default()),
        Some(&mut ContextReady::new(true)),
    );
    // Initialization may already have completed synchronously.
    state(|s| {
        if s.private.is_none() {
            s.private_pending = created;
        }
        s.private.clone()
    })
}

// SAFETY: CEF's x64 bootstrap calls this exported ABI with its module handle
// and sandbox data. Both remain borrowed for the duration of the entry point.
#[unsafe(no_mangle)]
unsafe extern "C" fn RunWinMain(
    instance: sys::HINSTANCE,
    _cmd: *mut u16,
    _show: i32,
    sandbox: *mut u8,
    _version_info: *mut std::ffi::c_void,
) -> i32 {
    // include/cef_api_versions.h, Windows CEF API 15800. Review with each SDK update.
    let hash = api_hash(sys::CEF_API_VERSION_LAST, 0);
    // SAFETY: CEF owns a static NUL-terminated string for any non-null result.
    if sandbox.is_null()
        || hash.is_null()
        || unsafe { std::ffi::CStr::from_ptr(hash) } != c"30117326d4dc19db39e31a890ef52c85b8680e76"
    {
        return 2;
    }
    let args = MainArgs { instance };
    let result = execute_process(Some(&args), None, sandbox);
    if result >= 0 {
        return result;
    }

    let Some(base) = std::env::var_os("LOCALAPPDATA") else {
        return 5;
    };
    let old = PathBuf::from(&base).join("PrivacyBrowser");
    let base = PathBuf::from(base).join("Knowhere");
    if adopt(&old, &base).is_err() {
        return 5;
    }
    // This is the only argument. CEF does not read the command line.
    let name = match std::env::args_os().nth(1).map(|a| a.into_string()) {
        None => None,
        Some(Ok(text)) if text.starts_with(PROFILE) => Some(text[PROFILE.len()..].to_owned()),
        Some(_) => return 5,
    };
    let Some(dir) = profile_folder(&base, name.as_deref()) else {
        return 5;
    };
    let Ok((prefs, navigation)) = Preferences::load(&dir) else {
        return 5;
    };
    // An earlier request to delete everything may have been interrupted.
    if finish_clear(&dir).is_err() {
        return 5;
    }
    let Ok((snapshot, recovered)) = load_session(&dir) else {
        return 5;
    };
    let Ok(filter_settings) = browser_privacy::Settings::load(&shield::directory(&dir)) else {
        return 5;
    };
    data::forget_visits(&dir);
    let mut tabs = Tabs::restore(snapshot);
    if tabs.items.is_empty() {
        tabs.create(navigation.home.clone(), false);
    }
    let profile = dir.join("CEF");
    let Some(profile) = profile.to_str() else {
        return 5;
    };
    let settings = Settings {
        root_cache_path: CefString::from(profile),

        no_sandbox: 0,
        command_line_args_disabled: 1,
        log_severity: LogSeverity::DISABLE,
        ..Default::default()
    };
    SESSION.set(Some(Session {
        prefs,
        navigation,
        tabs,
        views: HashMap::new(),
        icons: HashMap::new(),
        past_icons: HashMap::new(),
        regular: None,
        private: None,
        private_pending: None,
        live: 0,
        window: None,
        profile: dir.clone(),
        base,
        name,
        limited: filter_settings.limit_fingerprinting,
        writer: None,
        recovered,
        save_failed: false,
        closing: false,
        wiping: false,
        updating: None,
        prompted: false,
        start: Default::default(),
        opened: false,
        context_ready: false,
        filters_ready: false,
        filter_settings: Some(filter_settings),
    }));
    let mut app = Application::new();
    if initialize(Some(&args), Some(&settings), Some(&mut app), sandbox) != 1 {
        return 3;
    }
    run_message_loop();
    let filters_saved = shield::stop();
    library::stop();
    downloads::stop();
    update::stop();
    drop(app);
    let Some(mut session) = SESSION.take() else {
        shutdown();
        return 4;
    };
    session.views.clear();
    session.icons.clear();
    session.past_icons.clear();
    session.window = None;
    session.regular = None;
    session.private = None;
    session.private_pending = None;
    shutdown();
    data::forget_visits(&dir);
    data::forget_bounces(&dir);
    let Some(writer) = session.writer.take() else {
        return 6;
    };
    if !session.opened {
        return 4;
    }
    if writer.finish().is_err() || session.prefs.save(&dir).is_err() || !filters_saved {
        return 6;
    }
    if session.wiping && finish_clear(&dir).is_err() {
        return 6;
    }
    if let Some(release) = &session.updating
        && !update::install(session.base, release, session.name.as_deref())
    {
        return 7;
    }
    0
}
