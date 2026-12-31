//! Third-party cookie policy and deletion of browsing data.

use super::{shield, state, ui};
use browser_core::{TabId, WebAddress};
use browser_privacy::{Dns, Permission, WebRtc};
use cef::*;
use serde_json::{Value as Json, json};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MODE: &str = "profile.cookie_controls_mode";
/// Hides the link to go on after a certificate error. The refusal itself is in
/// the request handler.
const CERTIFICATE_OVERRIDE: &str = "ssl.error_override_allowed";
/// Chromium's own HTTPS upgrades fall back to HTTP without asking.
const SILENT_UPGRADES: [&str; 2] = [
    "https_upgrades.policy.upgrades_enabled",
    "https_first_balanced_mode_enabled",
];
/// Chromium would keep its own list of visited pages.
const NO_HISTORY: &str = "history.saving_disabled";
/// Chromium would also learn the visited sites to connect to them early.
const PREDICTION: &str = "net.network_prediction_options";
const NEVER: i32 = 2;
/// Chromium would save passwords, addresses and other form entries.
const FORM_MEMORY: [&str; 4] = [
    "credentials_enable_service",
    "credentials_enable_autosignin",
    "autofill.profile_enabled",
    "autofill.credit_card_enabled",
];
const EXCEPTIONS: &str = "profile.content_settings.exceptions.";
const DEFAULTS: &str = "profile.default_content_setting_values.";
const ALLOW: i32 = 1;
const BLOCK: i32 = 2;
const ASK: i32 = 3;
/// Nobody is asked about these, so nobody could allow them.
const ALWAYS_BLOCKED: [&str; 3] = ["idle_detection", "window_placement", "midi_sysex"];
/// Chromium stops asking for a while after some dismissed questions. That names
/// the site, and Site settings could not show it.
const DISMISSALS: &str = "permission_autoblocking_data";

fn set(context: &impl ImplPreferenceManager, name: &str, fill: impl FnOnce(&Value) -> i32) -> bool {
    let Some(mut value) = value_create().filter(|v| fill(v) == 1) else {
        return false;
    };
    let name = CefString::from(name);
    // CEF refuses the call without a place for the error text, and an empty
    // string would arrive as none.
    let mut error = CefString::from("-");
    context.set_preference(Some(&name), Some(&mut value), Some(&mut error)) == 1
}

/// Chromium enforces the policy for cookies and for storage without a
/// partition. The exceptions are replaced as a whole, so none outlives its
/// entry in our settings.
fn apply(context: &RequestContext, private: bool) -> bool {
    let sites = shield::cookie_exceptions(private);
    let block = i32::from(sites.is_some());
    let Some(mut rules) = dictionary_value_create() else {
        return false;
    };
    for site in sites.unwrap_or_default() {
        let Some(mut rule) = dictionary_value_create() else {
            return false;
        };
        rule.set_int(Some(&CefString::from("setting")), ALLOW);
        // Any embedded origin, on this top-level site.
        let key = CefString::from(format!("*,{site}").as_str());
        rules.set_dictionary(Some(&key), Some(&mut rule));
    }
    except(context, "cookies", &mut rules) && set(context, MODE, |v| v.set_int(block))
}

fn except(context: &RequestContext, kind: &str, rules: &mut DictionaryValue) -> bool {
    set(context, &format!("{EXCEPTIONS}{kind}"), |v| {
        v.set_dictionary(Some(rules))
    })
}

/// What Chromium calls a permission.
fn kinds(permission: Permission) -> &'static [&'static str] {
    match permission {
        Permission::Location => &["geolocation"],
        Permission::Camera => &["media_stream_camera"],
        Permission::Microphone => &["media_stream_mic"],
        Permission::Notifications => &["notifications"],
        Permission::Clipboard => &["clipboard"],
        Permission::LocalNetwork => &["local_network_access", "local_network", "loopback_network"],
        Permission::Fonts => &["local_fonts"],
        Permission::Sensors => &["sensors"],
    }
}

/// Chromium wants the port of an origin in every case.
fn pattern(origin: &str) -> String {
    let named = origin
        .rsplit(':')
        .next()
        .is_some_and(|port| port.parse::<u16>().is_ok());
    let port = match (named, origin.starts_with("https:")) {
        (true, _) => "",
        (_, true) => ":443",
        _ => ":80",
    };
    format!("{origin}{port},*")
}

/// Like the cookie choices, the answers in Chromium are replaced by ours.
fn apply_permissions(context: &RequestContext, private: bool) -> bool {
    let answers = shield::answers(private);
    let mut done = ALWAYS_BLOCKED
        .iter()
        .all(|kind| set(context, &format!("{DEFAULTS}{kind}"), |v| v.set_int(BLOCK)));
    for permission in Permission::ALL {
        let default = if shield::settings(|s| s.refuses(permission)) {
            BLOCK
        } else if permission == Permission::Sensors {
            // Chromium has no question for these.
            ALLOW
        } else {
            ASK
        };
        for kind in kinds(permission) {
            let Some(mut rules) = dictionary_value_create() else {
                return false;
            };
            for (origin, given) in &answers {
                if let Some(allow) = given.get(&permission)
                    && let Some(mut rule) = dictionary_value_create()
                {
                    let answer = if *allow { ALLOW } else { BLOCK };
                    rule.set_int(Some(&CefString::from("setting")), answer);
                    let key = CefString::from(pattern(origin).as_str());
                    rules.set_dictionary(Some(&key), Some(&mut rule));
                }
            }
            done &= set(context, &format!("{DEFAULTS}{kind}"), |v| {
                v.set_int(default)
            });
            done &= except(context, kind, &mut rules);
        }
    }
    done && dictionary_value_create().is_some_and(|mut none| except(context, DISMISSALS, &mut none))
}

/// For the whole browser, so also for private tabs.
pub fn apply_dns() {
    let (mode, server) = shield::settings(|s| (s.dns, s.dns_server.clone()));
    let (mode, server) = match mode {
        Dns::System => ("automatic", ""),
        Dns::Preferred => ("automatic", server.as_str()),
        Dns::Required => ("secure", server.as_str()),
    };
    let text = |text: &str| {
        let text = CefString::from(text);
        move |v: &Value| v.set_string(Some(&text))
    };
    if !preference_manager_get_global().is_some_and(|global| {
        set(&global, "dns_over_https.templates", text(server))
            && set(&global, "dns_over_https.mode", text(mode))
    }) {
        shield::problem("The choice for DNS could not be applied");
    }
}

pub fn protect(context: &RequestContext, private: bool) {
    if !set(context, CERTIFICATE_OVERRIDE, |v| v.set_bool(0)) {
        shield::problem("Certificate errors could be bypassed: the setting was refused");
    }
    if !SILENT_UPGRADES
        .iter()
        .all(|name| set(context, name, |v| v.set_bool(0)))
    {
        shield::problem("Pages could load without encryption: the setting was refused");
    }
    if !set(context, NO_HISTORY, |v| v.set_bool(1)) {
        shield::problem("The engine keeps its own list of visited pages: the setting was refused");
    }
    if !FORM_MEMORY
        .iter()
        .all(|name| set(context, name, |v| v.set_bool(0)))
    {
        shield::problem("The engine keeps what you enter in forms: the setting was refused");
    }
    if !set(context, PREDICTION, |v| v.set_int(NEVER)) {
        shield::problem("The engine connects to sites early: the setting was refused");
    }
    if !apply(context, private) {
        shield::problem("The third-party cookie choice could not be applied");
    }
    let addresses = CefString::from(match shield::settings(|s| s.webrtc) {
        WebRtc::Standard => "default",
        WebRtc::Public => "default_public_interface_only",
        WebRtc::Proxied => "disable_non_proxied_udp",
    });
    if !set(context, "webrtc.ip_handling_policy", |v| {
        v.set_string(Some(&addresses))
    }) {
        shield::problem("The choice for WebRTC could not be applied");
    }
    if !apply_permissions(context, private) {
        shield::problem("The permissions of sites could not be applied");
    }
}

pub fn apply_choices() {
    let (regular, private) = state(|s| (s.regular.clone(), s.private.clone()));
    for (context, private) in [(regular, false), (private, true)] {
        if let Some(context) = context {
            protect(&context, private);
        }
    }
}

// ---- Deletion ----

/// Chromium lists downloads, and earlier versions of this browser let it list
/// the visited pages and what was entered in forms. Call before CEF opens its profile or after it ended.
pub fn forget_visits(profile: &Path) {
    let folder = profile.join("CEF").join("Regular");
    for name in [
        "History",
        "History-journal",
        "Visited Links",
        "Top Sites",
        "Top Sites-journal",
        "Network Action Predictor",
        "Network Action Predictor-journal",
        "Web Data",
        "Web Data-journal",
        "DownloadMetadata",
    ] {
        let _ = std::fs::remove_file(folder.join(name));
    }
    let _ = std::fs::remove_dir_all(folder.join("shared_proto_db"));
}

fn empty(names: &[&str]) {
    let Some(context) = state(|s| s.regular.clone()) else {
        return;
    };
    for name in names {
        if let Some(mut none) = dictionary_value_create() {
            set(&context, name, |v| v.set_dictionary(Some(&mut none)));
        }
    }
}

static FORGET_BOUNCES: AtomicBool = AtomicBool::new(false);

/// Chromium's protection against redirect trackers lists the visited sites. The
/// file is in use until the engine ended, so it goes then, if history went.
pub fn forget_bounces(profile: &Path) {
    if FORGET_BOUNCES.load(Ordering::Relaxed) {
        for name in ["DIPS", "DIPS-wal", "DIPS-shm", "DIPS-journal"] {
            let _ = std::fs::remove_file(profile.join("CEF").join("Regular").join(name));
        }
    }
}

/// Chromium saves how much each site was used.
pub fn forget_use() {
    FORGET_BOUNCES.store(true, Ordering::Relaxed);
    empty(&[
        "profile.content_settings.exceptions.site_engagement",
        "profile.content_settings.exceptions.media_engagement",
    ]);
}

/// Chromium saves the zoom of each site, and with it the name of the site.
/// Open pages keep their size until the browser ends.
pub fn forget_zoom() {
    empty(&["partition.per_host_zoom_levels"]);
}

const DONE: &str = "All cookies were deleted. Other data of sites was kept.";
const FAILED: &str = "The data could not be deleted.";
const SITE_DONE: &str = "Data of this site was deleted. Open pages can store new data.";

pub enum Step {
    /// Received all cookies. Delete those of this page.
    Cookies(WebAddress),
    Finish(&'static str),
}

/// Cookies that this host can read, or that its subdomains use.
fn concerns(host: &str, domain: &str) -> bool {
    let domain = domain.trim_start_matches('.');
    let under = |a: &str, b: &str| a.strip_suffix(b).is_some_and(|a| a.ends_with('.'));
    domain == host || under(host, domain) || under(domain, host)
}

wrap_completion_callback! {
    struct SignedOut {}
    impl CompletionCallback {}
}
wrap_delete_cookies_callback! {
    struct CookiesCleared { tab: TabId }
    impl DeleteCookiesCallback {
        fn on_complete(&self, _deleted: i32) {
            ui::post(ui::Cmd::Tell(self.tab, DONE));
        }
    }
}

/// Chromium has no command for the other data of all sites while it runs.
pub fn clear_cookies(tab: TabId) {
    let Some(context) = state(|s| s.regular.clone()) else {
        return;
    };
    // CEF crashes here without a callback.
    context.clear_http_auth_credentials(Some(&mut SignedOut::new()));
    let sent = context
        .cookie_manager(None)
        .map(|m| m.delete_cookies(None, None, Some(&mut CookiesCleared::new(tab))));
    if sent != Some(1) {
        ui::post(ui::Cmd::Tell(tab, FAILED));
    }
}

/// `tab` must be regular: the messages act on the data of its context.
pub fn clear_site(tab: TabId, page: WebAddress) {
    shield::clear_step(
        tab,
        "Storage.getCookies",
        json!({}),
        Some(Step::Cookies(page)),
    );
}

pub fn advance(tab: TabId, step: Step, answer: &Json) {
    if answer.get("error").is_some() {
        return ui::post(ui::Cmd::Tell(tab, FAILED));
    }
    match step {
        Step::Finish(text) => ui::post(ui::Cmd::Tell(tab, text)),
        Step::Cookies(page) => {
            for cookie in answer["result"]["cookies"].as_array().into_iter().flatten() {
                let partition = &cookie["partitionKey"];
                let owner = partition["topLevelSite"]
                    .as_str()
                    .and_then(|site| WebAddress::parse(site).ok());
                if concerns(page.host(), cookie["domain"].as_str().unwrap_or_default())
                    || owner.is_some_and(|site| concerns(page.host(), site.host()))
                {
                    let mut params = json!({
                        "name": cookie["name"], "domain": cookie["domain"], "path": cookie["path"],
                    });
                    if !partition.is_null() {
                        params["partitionKey"] = partition.clone();
                    }
                    shield::clear_step(tab, "Network.deleteCookies", params, None);
                }
            }
            let rest = page.as_str().split_once("://").map_or("", |u| u.1);
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            for (scheme, step) in [("http", None), ("https", Some(Step::Finish(SITE_DONE)))] {
                shield::clear_step(
                    tab,
                    "Storage.clearDataForOrigin",
                    json!({"origin": format!("{scheme}://{authority}"), "storageTypes": "all"}),
                    step,
                );
            }
        }
    }
}

wrap_completion_callback! {
    struct CacheCleared { tab: TabId }
    impl CompletionCallback {
        fn on_complete(&self) {
            ui::post(ui::Cmd::Tell(self.tab, "Cached files were deleted."));
        }
    }
}

pub fn clear_cache(tab: TabId) {
    if let Some(context) = state(|s| s.regular.clone()) {
        context.clear_http_cache(Some(&mut CacheCleared::new(tab)));
    }
}
