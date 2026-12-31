//! HTTPS-first for top-level pages. An address is only loaded without
//! encryption after the user agreed to that for its host. Certificate errors
//! are failures like any other; nothing here can accept a certificate.

use super::{
    shield,
    ui::{self, Cmd},
};
use browser_core::{TabId, WebAddress};
use browser_privacy::Feature;
use cef::*;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

pub const ABORTED: i32 = -3;
const SLOW_MS: i64 = 10_000;
/// Failures that HTTP would share: blocked by the client, network changed or
/// suspended, no such name, no connection.
const SHARED_FAILURES: [i32; 6] = [-20, -21, -27, -105, -106, -137];

/// The latest top-level load of a tab.
#[derive(Default)]
struct Load {
    id: u64,
    /// HTTP addresses that this load replaced by HTTPS.
    tried: Vec<WebAddress>,
    /// HTTPS was not typed but added to this address.
    guess: Option<WebAddress>,
    /// The secure address leads back to this one, so the load was cancelled.
    looped: Option<WebAddress>,
}
static LOADS: LazyLock<Mutex<HashMap<TabId, Load>>> = LazyLock::new(Mutex::default);

fn loads() -> MutexGuard<'static, HashMap<TabId, Load>> {
    LOADS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The user entered an address without a scheme.
pub fn guessed(tab: TabId, url: &WebAddress) {
    loads().entry(tab).or_default().guess = Some(url.clone());
}

/// Runs on the IO thread for every top-level request and redirect target.
pub fn check(tab: TabId, private: bool, request: &mut Request) -> ReturnValue {
    let Ok(url) = WebAddress::parse(&CefString::from(&request.url()).to_string()) else {
        return ReturnValue::CONTINUE;
    };
    let id = request.identifier();
    let mut loads = loads();
    let load = loads.entry(tab).or_default();
    if load.id != id {
        let guess = load.guess.take();
        *load = Load {
            id,
            ..Default::default()
        };
        if guess.is_some_and(|g| g == url)
            && let Some(plain) = url.downgraded()
        {
            load.tried.push(plain);
            ui::post_after(Cmd::Slow(tab, id), SLOW_MS);
        }
    }
    // A redirect would drop the body of anything but a GET.
    if CefString::from(&request.method()).to_string() != "GET" {
        return ReturnValue::CONTINUE;
    }
    let Some(secure) = url.upgraded() else {
        return ReturnValue::CONTINUE;
    };
    if !shield::active(Feature::Https, url.host(), private) {
        return ReturnValue::CONTINUE;
    }
    if load.tried.contains(&url) {
        load.tried.clear();
        load.looped = Some(url);
        return ReturnValue::CANCEL;
    }
    if load.tried.is_empty() {
        ui::post_after(Cmd::Slow(tab, id), SLOW_MS);
    }
    load.tried.push(url);
    request.set_url(Some(&CefString::from(secure.as_str())));
    ReturnValue::CONTINUE
}

/// The HTTP address to offer after a failed load, if HTTPS was our idea, and
/// what is wrong with HTTPS.
pub fn failed(tab: TabId, url: &str, code: i32) -> Option<(WebAddress, &'static str)> {
    let tried = {
        let mut loads = loads();
        let load = loads.get_mut(&tab)?;
        if let Some(url) = load.looped.take() {
            return Some((url, "sends encrypted requests back to HTTP."));
        }
        // The addresses may already belong to the load that replaced this one.
        if code == ABORTED {
            return None;
        }
        std::mem::take(&mut load.tried)
    };
    let failed = WebAddress::parse(url).ok()?;
    if SHARED_FAILURES.contains(&code) || !failed.as_str().starts_with("https:") {
        return None;
    }
    let reason = if (-299..=-200).contains(&code) {
        "has no valid certificate for an encrypted connection."
    } else {
        "could not be reached over an encrypted connection."
    };
    let url = tried
        .into_iter()
        .rev()
        .find(|u| u.host() == failed.host())?;
    Some((url, reason))
}

/// A page arrived, so its load needs no alternative any more.
pub fn committed(tab: TabId) {
    if let Some(load) = loads().get_mut(&tab) {
        load.tried.clear();
    }
}

/// The address to offer if this load still has no answer.
pub fn waiting(tab: TabId, id: u64) -> Option<WebAddress> {
    let loads = loads();
    loads
        .get(&tab)
        .filter(|l| l.id == id)?
        .tried
        .last()
        .cloned()
}

pub fn closed(tab: TabId) {
    loads().remove(&tab);
}
