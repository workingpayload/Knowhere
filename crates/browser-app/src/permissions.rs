//! Questions of pages for things like the camera. The user answers them in the
//! notice bar, and the answer counts for the page in the tab, also when a frame
//! in it asked.

use super::{data, panel, shield, state, ui};
use browser_core::{TabId, WebAddress};
use browser_privacy::Permission;
use cef::*;
use std::{cell::Cell, rc::Rc};

const MICROPHONE: u32 = 1; // CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE
const CAMERA: u32 = 2; // CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE

/// cef_permission_request_types_t
const PROMPTS: [(u32, Permission); 10] = [
    (1 << 2, Permission::Camera),
    (1 << 4, Permission::Clipboard),
    (1 << 7, Permission::Fonts),
    (1 << 8, Permission::Location),
    (1 << 12, Permission::Microphone),
    (1 << 15, Permission::Notifications),
    (1 << 25, Permission::LocalNetwork),
    (1 << 26, Permission::LocalNetwork),
    (1 << 27, Permission::LocalNetwork),
    (1 << 28, Permission::Sensors),
];

enum Callback {
    /// With what was requested. Chromium expects exactly that when it is allowed.
    Media(MediaAccessCallback, u32),
    Prompt(PermissionPromptCallback, u64),
}

impl Callback {
    fn answer(self, allow: Option<bool>) {
        match (self, allow) {
            (Self::Media(callback, wanted), Some(true)) => callback.cont(wanted),
            (Self::Media(callback, _), _) => callback.cancel(),
            (Self::Prompt(callback, _), allow) => callback.cont(match allow {
                Some(true) => PermissionRequestResult::ACCEPT,
                Some(false) => PermissionRequestResult::DENY,
                None => PermissionRequestResult::DISMISS,
            }),
        }
    }
}

/// The page always gets an answer, whatever happens to the question.
struct Waiting(Cell<Option<Callback>>);
impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(callback) = self.0.take() {
            callback.answer(None);
            ui::later(data::apply_choices);
        }
    }
}

#[derive(Clone)]
pub struct Request {
    waiting: Rc<Waiting>,
    /// None for a camera or a microphone.
    id: Option<u64>,
    origin: String,
    wanted: Vec<Permission>,
    private: bool,
}

impl Request {
    pub fn is(&self, id: u64) -> bool {
        self.id == Some(id)
    }

    pub fn answer(self, allow: bool) {
        shield::answered(&self.origin, &self.wanted, allow, self.private);
        if let Some(callback) = self.waiting.0.take() {
            callback.answer(Some(allow));
        }
        ui::later(|| {
            data::apply_choices();
            super::browse::page_changed();
        });
    }
}

/// An origin as people read it.
pub fn place(origin: &str) -> String {
    panel::short(origin.strip_prefix("https://").unwrap_or(origin))
}

fn wish(permission: Permission) -> &'static str {
    match permission {
        Permission::Location => "know your location",
        Permission::Camera => "use your camera",
        Permission::Microphone => "use your microphone",
        Permission::Notifications => "show notifications",
        Permission::Clipboard => "read what you copied",
        Permission::LocalNetwork => "connect to this computer and devices near it",
        Permission::Fonts => "see your installed fonts",
        Permission::Sensors => "read the motion sensors",
    }
}

fn ask(
    tab: TabId,
    browser: Option<&mut Browser>,
    asking: Option<&CefString>,
    wanted: Vec<Permission>,
    callback: Callback,
) {
    let page = browser
        .and_then(|b| b.main_frame())
        .and_then(|f| WebAddress::parse(&CefString::from(&f.url()).to_string()).ok());
    let private = state(|s| s.tabs.get(tab).map(|t| t.private));
    let (Some(page), Some(private)) = (page, private) else {
        return callback.answer(Some(false));
    };
    let origin = page.origin();
    if let Some(allow) = shield::decided(&origin, &wanted, private) {
        return callback.answer(Some(allow));
    }
    let wishes: Vec<_> = wanted.iter().map(|p| wish(*p)).collect();
    let frame = asking
        .and_then(|o| WebAddress::parse(&o.to_string()).ok())
        .map(|o| o.origin())
        .filter(|o| *o != origin)
        .map(|o| format!(" for content from {}", place(&o)))
        .unwrap_or_default();
    let kept = if private {
        "The answer is kept until the last private tab closes."
    } else {
        "The answer is saved for this site."
    };
    let text = format!(
        "{} wants to {}{frame}. {kept}",
        place(&origin),
        wishes.join(" and ")
    );
    let id = match callback {
        Callback::Prompt(_, id) => Some(id),
        Callback::Media(..) => None,
    };
    let request = Request {
        waiting: Rc::new(Waiting(Cell::new(Some(callback)))),
        id,
        origin,
        wanted,
        private,
    };
    panel::tell(tab, text, Some(panel::Act::Ask(request)));
}

wrap_permission_handler! {
    pub struct Handler { tab: TabId }
    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            origin: Option<&CefString>,
            requested: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            // There is no way to choose a screen or a window to share.
            if requested == 0 || requested & !(MICROPHONE | CAMERA) != 0 {
                callback.cancel();
                return 1;
            }
            let wanted = [(CAMERA, Permission::Camera), (MICROPHONE, Permission::Microphone)]
                .into_iter()
                .filter(|(bit, _)| requested & bit != 0)
                .map(|(_, permission)| permission)
                .collect();
            ask(self.tab, browser, origin, wanted, Callback::Media(callback, requested));
            1
        }
        fn on_show_permission_prompt(
            &self,
            browser: Option<&mut Browser>,
            id: u64,
            origin: Option<&CefString>,
            requested: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            let mut wanted = Vec::new();
            let mut rest = requested;
            for (bit, permission) in PROMPTS {
                if requested & bit != 0 {
                    rest &= !bit;
                    if !wanted.contains(&permission) {
                        wanted.push(permission);
                    }
                }
            }
            // CEF does not allow what nobody answers.
            if rest != 0 || wanted.is_empty() {
                return 0;
            }
            ask(self.tab, browser, origin, wanted, Callback::Prompt(callback, id));
            1
        }
        fn on_dismiss_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            id: u64,
            _result: PermissionRequestResult,
        ) {
            panel::withdraw(self.tab, Some(id));
        }
    }
}
