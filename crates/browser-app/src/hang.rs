//! Finds pages that hang. Chromium says nothing about them while a DevTools
//! channel is open, and the shield always has one. So the page in front has to
//! answer over that channel from time to time.

use super::{panel, shield, state, ui};
use browser_core::TabId;
use cef::*;
use std::{cell::RefCell, collections::HashMap};

const CHECK_MS: i64 = 5000;
/// Checks without an answer. Counted instead of timed, because the computer may
/// have slept.
const PATIENCE: u32 = 3;

#[derive(Default)]
struct Watch {
    /// The message that the page has not answered.
    waiting: Option<i64>,
    missed: u32,
    told: bool,
    /// A page with an open dialog, like alert(), waits for the user.
    dialog: bool,
}
thread_local! {
    static WATCHES: RefCell<HashMap<TabId, Watch>> = RefCell::default();
}
fn watch<T>(id: TabId, f: impl FnOnce(&mut Watch) -> T) -> T {
    WATCHES.with_borrow_mut(|w| f(w.entry(id).or_default()))
}

pub fn check() {
    ui::post_after(ui::Cmd::call(check), CHECK_MS);
    let (loaded, shown) = state(|s| {
        let loaded: Vec<_> = s.views.keys().copied().collect();
        (loaded, s.tabs.shown())
    });
    WATCHES.with_borrow_mut(|w| w.retain(|id, _| loaded.contains(id)));
    for id in loaded {
        if !shown.contains(&id) || shield::opening(id) {
            watch(id, |w| (w.waiting, w.missed) = (None, 0));
            continue;
        }
        let (ask, late) = watch(id, |w| {
            if w.waiting.is_some() && !w.dialog {
                w.missed += 1;
            }
            (w.waiting.is_none(), w.missed >= PATIENCE && !w.told)
        });
        if ask {
            let message = shield::ping(id);
            watch(id, |w| w.waiting = Some(message));
        }
        // A question in the bar is more important.
        if late && !panel::asks(id) {
            watch(id, |w| w.told = true);
            panel::tell(
                id,
                "This page does not answer. You can wait, or stop it and lose what you entered."
                    .into(),
                Some(panel::Act::Stop),
            );
        }
    }
}

pub fn answered(id: TabId, message: i64) {
    let was_told = watch(id, |w| {
        if w.waiting != Some(message) {
            return false;
        }
        (w.waiting, w.missed) = (None, 0);
        std::mem::take(&mut w.told)
    });
    if was_told {
        panel::responsive(id);
    }
}

pub fn dialog(id: TabId, open: bool) {
    watch(id, |w| (w.dialog, w.missed) = (open, 0));
}

/// Another document, or none, is in the tab.
pub fn committed(id: TabId) {
    watch(id, |w| *w = Watch::default());
}

/// End the process of the page.
pub fn stop(id: TabId) {
    let browser = state(|s| s.views.get(&id).cloned()).and_then(|v| v.browser());
    if let (Some(browser), Some(tasks)) = (browser, task_manager_get()) {
        tasks.kill_task(tasks.task_id_for_browser_id(browser.identifier()));
    }
}
