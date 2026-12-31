use cef::*;
use std::{
    fs::OpenOptions,
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
};

const HTTPS: &str = "https://example.com/";
static LOCAL_OK: AtomicBool = AtomicBool::new(false);
static HTTPS_OK: AtomicBool = AtomicBool::new(false);

fn record(event: &str) {
    let Some(dir) = std::env::var_os("PROBE_RUN") else {
        return;
    };
    if let Ok(mut log) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::path::PathBuf::from(dir).join("probe.log"))
    {
        let _ = writeln!(log, "{event}");
    }
}

wrap_app! {
    struct Probe;
    impl App {
        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(Startup::new())
        }
    }
}

wrap_browser_process_handler! {
    struct Startup;
    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            let info = WindowInfo { runtime_style: RuntimeStyle::ALLOY, ..Default::default() }
                .set_as_popup(Default::default(), "Level 1 CEF probe");
            let Ok(local) = std::env::var("PROBE_FIXTURE") else {
                quit_message_loop();
                return;
            };
            if browser_host_create_browser(Some(&info), Some(&mut Callbacks::new()),
                Some(&CefString::from(local.as_str())), Some(&BrowserSettings::default()), None, None) == 0 {
                record("Window creation failed");
                quit_message_loop();
            }
        }
    }
}

wrap_client! {
    struct Callbacks;
    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(Lifetime::new()) }
        fn display_handler(&self) -> Option<DisplayHandler> { Some(Titles::new()) }
        fn load_handler(&self) -> Option<LoadHandler> { Some(Loads::new()) }
    }
}

wrap_life_span_handler! {
    struct Lifetime;
    impl LifeSpanHandler {
        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            record("Before close");
            quit_message_loop();
        }
    }
}

wrap_display_handler! {
    struct Titles;
    impl DisplayHandler {
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            let Some(frame) = browser.and_then(|b| b.main_frame()) else { return };
            let url = CefString::from(&frame.url()).to_string();
            let title = title.map(ToString::to_string).unwrap_or_default();
            if title == "CEF probe passed" && std::env::var("PROBE_FIXTURE").as_ref() == Ok(&url)
                && !LOCAL_OK.swap(true, Ordering::Relaxed) {
                record("Local CSS layout and JavaScript passed");
                post_delayed_task(ThreadId::UI, Some(&mut Navigate::new(frame)), 8000);
            }
            if title == "Example Domain" && url == HTTPS {
                record("Example Domain title");
            }
        }
    }
}

wrap_task! {
    struct Navigate { frame: Frame }
    impl Task {
        fn execute(&self) {
            if self.frame.is_valid() != 0 {
                self.frame.load_url(Some(&CefString::from(HTTPS)));
            }
        }
    }
}

wrap_load_handler! {
    struct Loads;
    impl LoadHandler {
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, status: i32) {
            if let Some(frame) = frame
                && frame.is_main() != 0 && status == 200
                && CefString::from(&frame.url()).to_string() == HTTPS
                && LOCAL_OK.load(Ordering::Relaxed) {
                HTTPS_OK.store(true, Ordering::Relaxed);
                record("HTTPS 200");
            }
        }
        fn on_load_error(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>,
            code: Errorcode, _text: Option<&CefString>, _url: Option<&CefString>) {
            record(&format!("Load error {code:?}"));
        }
    }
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
    let Ok(profile) = std::env::var("PROBE_PROFILE") else {
        return 5;
    };
    let Ok(run) = std::env::var("PROBE_RUN") else {
        return 5;
    };
    let settings = Settings {
        root_cache_path: CefString::from(profile.as_str()),
        no_sandbox: 0,
        command_line_args_disabled: 1,
        log_file: CefString::from(format!("{run}/cef.log").as_str()),
        ..Default::default()
    };
    let mut app = Probe::new();
    if initialize(Some(&args), Some(&settings), Some(&mut app), sandbox) != 1 {
        record("Initialization failed");
        return 3;
    }
    record("Initialized with bootstrap sandbox");
    run_message_loop();
    drop(app);
    shutdown();
    record("Shutdown complete");
    if HTTPS_OK.load(Ordering::Relaxed) {
        0
    } else {
        4
    }
}
