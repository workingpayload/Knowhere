//! The IDs of all commands and views, the keys, and the names of commands for
//! the menus and the palette.

use super::{shield, state, update};
use browser_core::{Tab, WebAddress};
use browser_privacy::{DNS_SERVERS, Dns, Feature, Permission, WebRtc};
use browser_storage::{FileKind, Sleep, Theme};

pub const BACK: i32 = 1;
pub const FORWARD: i32 = 2;
pub const RELOAD: i32 = 3;
pub const HOME: i32 = 4;
pub const STATUS: i32 = 5;
pub const ADDRESS: i32 = 6;
pub const STRIP: i32 = 7;
pub const NEW_TAB: i32 = 8;
pub const MENU: i32 = 9;
pub const NEW_PRIVATE: i32 = 10;
pub const DUPLICATE: i32 = 11;
pub const CLOSE: i32 = 12;
pub const REOPEN: i32 = 13;
pub const NEXT: i32 = 14;
pub const PREVIOUS: i32 = 15;
pub const MOVE_LEFT: i32 = 16;
pub const MOVE_RIGHT: i32 = 17;
pub const CLOSE_ALT: i32 = 18;
pub const RELOAD_ALT: i32 = 19;
pub const SELECT: i32 = 20; // through 28 for Ctrl+1 to Ctrl+9
pub const SHIELD: i32 = 30;
pub const SITE: i32 = 31; // One for each feature, through 34.
pub const ALL: i32 = 35; // Likewise, through 38.
pub const SHIELD_INFO: i32 = 40; // Disabled lines of text, through 59.
pub const INSPECT: i32 = 60;
pub const UPDATE: i32 = 61;
pub const EDIT: i32 = 62;
pub const RELOAD_RULES: i32 = 63;
pub const CLEAR_SITE: i32 = 64;
pub const CLEAR_COOKIES: i32 = 65;
pub const CLEAR_CACHE: i32 = 66;
pub const FORGET_CLOSED: i32 = 67;
pub const CLEAR_ALL: i32 = 68;
pub const CLOSE_PRIVATE: i32 = 69;
pub const ALL_SITES: i32 = 70; // Submenus.
pub const CLEARING: i32 = 71;
pub const LISTS: i32 = 72;
// The views of the panel module use 80 through 87.
pub const MORE: i32 = 90;
pub const STAR: i32 = 91;
pub const BOOKMARK: i32 = 100;
pub const BOOKMARKS: i32 = 101;
pub const HISTORY: i32 = 102;
pub const DOWNLOADS: i32 = 103;
pub const FIND: i32 = 104;
pub const FIND_NEXT: i32 = 105;
pub const FIND_PREVIOUS: i32 = 106;
pub const ZOOM_IN: i32 = 107;
pub const ZOOM_OUT: i32 = 108;
pub const ZOOM_RESET: i32 = 109;
pub const PRINT: i32 = 110;
pub const SAVE_HISTORY: i32 = 111;
pub const ENGINES: i32 = 112;
pub const SEARCH: i32 = 113; // Submenus.
pub const ZOOM: i32 = 114;
// The same commands on other keys.
pub const ZOOM_IN_SHIFT: i32 = 115;
pub const ZOOM_IN_PAD: i32 = 116;
pub const ZOOM_OUT_PAD: i32 = 117;
pub const ZOOM_RESET_PAD: i32 = 118;
pub const IMPORT: i32 = 120;
pub const EXPORT: i32 = 121;
pub const CLEAR_HOUR: i32 = 122;
pub const CLEAR_HISTORY: i32 = 123;
pub const CLEAR_DOWNLOADS: i32 = 124;
pub const PIN: i32 = 125;
pub const GROUP_NEW: i32 = 126;
pub const GROUP_LEAVE: i32 = 127;
pub const GROUP_RENAME: i32 = 128;
pub const GROUP_TOGGLE: i32 = 129;
pub const GROUP_END: i32 = 130;
pub const SPLIT: i32 = 131;
pub const SPLIT_END: i32 = 132;
pub const OTHER_PANE: i32 = 133;
pub const PALETTE: i32 = 134;
pub const SETTINGS: i32 = 135;
pub const SITES: i32 = 136;
pub const PRIVACY: i32 = 137;
pub const VERTICAL: i32 = 138;
pub const NEXT_AREA: i32 = 139;
pub const ENGINE: i32 = 140; // One for each search engine, through 179.
// Suggestions use 200 through 205, the palette 210 through 218, the arrow keys
// 230 through 235, the list 300 through 308, the find bar 320
// through 325, and the rows of the list 500 through 949.
pub const PREVIOUS_AREA: i32 = 180;
pub const THEME: i32 = 181; // One for each theme, through 183.
pub const JOINS: i32 = 184; // Submenus.
pub const GROUP: i32 = 185;
pub const SPLITS: i32 = 186;
pub const APPEARANCE: i32 = 187;
pub const COLORS: i32 = 188;
pub const GROUP_COLOR: i32 = 190; // One for each color, through 195.
pub const WEBRTC: i32 = 236; // One for each choice, through 238.
pub const DNS: i32 = 239; // One for each choice, through 241.
pub const DNS_SERVER: i32 = 242; // One for each built-in server, through 244.
pub const LIMIT: i32 = 246;
pub const PERMISSION: i32 = 247; // One for each permission, through 254.
pub const PROFILES: i32 = 255;
pub const SLEEP: i32 = 256; // One for each choice, through 258.
pub const UNLOAD: i32 = 259;
pub const RESOURCES: i32 = 260;
pub const VERSION: i32 = 261;
pub const CHECK_UPDATES: i32 = 262;
pub const AT_ONCE: i32 = 263; // One for each choice, through 266.
pub const KIND: i32 = 310; // All files, then one for each kind, through 317.
pub const JOIN: i32 = 330; // One for each group in the menu, through 393.
pub const CHIP: i32 = 400; // One for each group among the tabs, through 463.
pub const SPLIT_WITH: i32 = 465; // One for each tab in the menu, through 499.
// Views that contain others.
pub const TOOLBAR: i32 = 92;
pub const BODY: i32 = 93;
pub const COLUMN: i32 = 94;
pub const COLUMN_LIST: i32 = 95;
pub const PAGES: i32 = 96;
pub const STRIP_ROW: i32 = 97;
pub const OPENER: i32 = 98;
pub const PROTECTIONS: [&str; 4] = [
    "Block ads",
    "Block trackers",
    "Block third-party cookies",
    "Use encrypted connections first",
];
pub const WEBRTC_CHOICES: [(WebRtc, &str); 3] = [
    (
        WebRtc::Public,
        "use only the address that websites see anyway",
    ),
    (WebRtc::Proxied, "no direct connections, most calls fail"),
    (WebRtc::Standard, "no limits, like Chromium"),
];
pub const DNS_CHOICES: [(Dns, &str); 3] = [
    (
        Dns::System,
        "the server of Windows, encrypted only if Chromium knows how",
    ),
    (
        Dns::Preferred,
        "the secure server, but unencrypted without a message if it does not answer",
    ),
    (
        Dns::Required,
        "only the secure server, pages fail without it",
    ),
];
pub const SLEEP_CHOICES: [(Sleep, &str); 3] = [
    (Sleep::Off, "always keep running"),
    (Sleep::Pause, "pause after 5 minutes"),
    (
        Sleep::Unload,
        "pause after 5 minutes, unload after an hour and load again when selected",
    ),
];
/// As many as can run at all.
pub const AT_ONCE_CHOICES: [(u8, &str); 4] = [
    (1, "one"),
    (3, "three"),
    (5, "five"),
    (20, "all that were started"),
];
pub const KINDS: [(Option<FileKind>, &str); 8] = [
    (None, "All types"),
    (Some(FileKind::Video), "Video"),
    (Some(FileKind::Audio), "Audio"),
    (Some(FileKind::Picture), "Pictures"),
    (Some(FileKind::Document), "Documents"),
    (Some(FileKind::Archive), "Archives"),
    (Some(FileKind::Program), "Programs"),
    (Some(FileKind::Other), "Other files"),
];
pub const PERMISSIONS: [&str; 8] = [
    "Location",
    "Camera",
    "Microphone",
    "Notifications",
    "Clipboard",
    "Local network",
    "Installed fonts",
    "Motion sensors",
];
/// Each tab owns four IDs: its button and its close button, then its title in
/// the split screen and the button that ends it.
pub const TAB_BASE: i32 = 1000;

// Command, Windows key code, shift, ctrl, alt.
pub const SHORTCUTS: [(i32, i32, i32, i32, i32); 37] = [
    (ADDRESS, 76, 0, 1, 0),
    (NEW_TAB, 84, 0, 1, 0),
    (NEW_PRIVATE, 78, 1, 1, 0),
    (DUPLICATE, 75, 1, 1, 0),
    (CLOSE, 87, 0, 1, 0),
    (CLOSE_ALT, 115, 0, 1, 0),
    (REOPEN, 84, 1, 1, 0),
    (NEXT, 9, 0, 1, 0),
    (PREVIOUS, 9, 1, 1, 0),
    (MOVE_LEFT, 33, 1, 1, 0),
    (MOVE_RIGHT, 34, 1, 1, 0),
    (RELOAD, 82, 0, 1, 0),
    (RELOAD_ALT, 116, 0, 0, 0),
    (BACK, 37, 0, 0, 1),
    (FORWARD, 39, 0, 0, 1),
    (HOME, 36, 0, 0, 1),
    (SELECT, 49, 0, 1, 0),
    (SELECT + 1, 50, 0, 1, 0),
    (SELECT + 8, 57, 0, 1, 0),
    (BOOKMARK, 68, 0, 1, 0),
    (BOOKMARKS, 79, 1, 1, 0),
    (HISTORY, 72, 0, 1, 0),
    (DOWNLOADS, 74, 0, 1, 0),
    (FIND, 70, 0, 1, 0),
    (FIND_NEXT, 114, 0, 0, 0),
    (FIND_PREVIOUS, 114, 1, 0, 0),
    (ZOOM_IN, 187, 0, 1, 0),
    (ZOOM_IN_SHIFT, 187, 1, 1, 0),
    (ZOOM_IN_PAD, 107, 0, 1, 0),
    (ZOOM_OUT, 189, 0, 1, 0),
    (ZOOM_OUT_PAD, 109, 0, 1, 0),
    (ZOOM_RESET, 48, 0, 1, 0),
    (ZOOM_RESET_PAD, 96, 0, 1, 0),
    (PRINT, 80, 0, 1, 0),
    (PALETTE, 80, 1, 1, 0),
    (NEXT_AREA, 117, 0, 0, 0),
    (PREVIOUS_AREA, 117, 1, 0, 0),
];
pub const THEMES: [(Theme, &str); 3] = [
    (Theme::System, "same as Windows"),
    (Theme::Light, "light"),
    (Theme::Dark, "dark"),
];

/// What the palette offers, in this order.
const LISTED: &[i32] = &[
    NEW_TAB,
    NEW_PRIVATE,
    DUPLICATE,
    REOPEN,
    CLOSE,
    CLOSE_PRIVATE,
    NEXT,
    PREVIOUS,
    MOVE_LEFT,
    MOVE_RIGHT,
    PIN,
    GROUP_NEW,
    GROUP_RENAME,
    GROUP_TOGGLE,
    GROUP_LEAVE,
    GROUP_END,
    SPLIT,
    OTHER_PANE,
    SPLIT_END,
    VERTICAL,
    BACK,
    FORWARD,
    RELOAD,
    HOME,
    ADDRESS,
    FIND,
    ZOOM_IN,
    ZOOM_OUT,
    ZOOM_RESET,
    PRINT,
    BOOKMARK,
    BOOKMARKS,
    HISTORY,
    DOWNLOADS,
    SETTINGS,
    SITES,
    PRIVACY,
    INSPECT,
    THEME,
    THEME + 1,
    THEME + 2,
    SITE,
    SITE + 1,
    SITE + 2,
    SITE + 3,
    ALL,
    ALL + 1,
    ALL + 2,
    ALL + 3,
    WEBRTC,
    WEBRTC + 1,
    WEBRTC + 2,
    DNS,
    DNS + 1,
    DNS + 2,
    DNS_SERVER,
    DNS_SERVER + 1,
    DNS_SERVER + 2,
    LIMIT,
    PERMISSION,
    PERMISSION + 1,
    PERMISSION + 2,
    PERMISSION + 3,
    PERMISSION + 4,
    PERMISSION + 5,
    PERMISSION + 6,
    PERMISSION + 7,
    PROFILES,
    RESOURCES,
    UNLOAD,
    SLEEP,
    SLEEP + 1,
    SLEEP + 2,
    AT_ONCE,
    AT_ONCE + 1,
    AT_ONCE + 2,
    AT_ONCE + 3,
    SAVE_HISTORY,
    VERSION,
    CHECK_UPDATES,
    ENGINES,
    IMPORT,
    EXPORT,
    UPDATE,
    EDIT,
    RELOAD_RULES,
    CLEAR_SITE,
    CLEAR_COOKIES,
    CLEAR_CACHE,
    CLEAR_HOUR,
    CLEAR_HISTORY,
    CLEAR_DOWNLOADS,
    FORGET_CLOSED,
    CLEAR_ALL,
    NEXT_AREA,
    PREVIOUS_AREA,
    SELECT,
    SELECT + 8,
];

pub fn active<T>(f: impl FnOnce(&Tab) -> T) -> Option<T> {
    state(|s| s.tabs.active.and_then(|id| s.tabs.get(id)).map(f))
}

/// The site of the active page.
pub fn site() -> Option<String> {
    let address = active(|t| t.page.address.clone())?;
    WebAddress::parse(&address)
        .ok()
        .map(|a| a.host().to_owned())
}

/// Whether the command can do something now.
pub fn available(id: i32) -> bool {
    let regular = || active(|t| !t.private) == Some(true);
    match id {
        BACK => active(|t| t.page.can_go_back) == Some(true),
        FORWARD => active(|t| t.page.can_go_forward) == Some(true),
        REOPEN => state(|s| s.tabs.can_reopen()),
        CLOSE_PRIVATE => state(|s| s.tabs.items.iter().any(|t| t.private)),
        GROUP_LEAVE..=GROUP_END => active(|t| t.group.is_some()) == Some(true),
        SPLIT_END | OTHER_PANE => state(|s| s.tabs.partner().is_some()),
        BOOKMARK => site().is_some(),
        VERSION => update::available(),
        CHECK_UPDATES => update::supported(),
        SITE..=34 => site().is_some() && shield::is_on(Feature::ALL[(id - SITE) as usize]),
        CLEAR_SITE => regular() && site().is_some(),
        CLEAR_COOKIES..=CLEAR_ALL | CLEAR_HOUR..=CLEAR_DOWNLOADS => regular(),
        _ => true,
    }
}

pub fn name(id: i32) -> String {
    let fixed = match id {
        NEW_TAB => "New tab",
        NEW_PRIVATE => "New private tab",
        DUPLICATE => "Duplicate tab",
        REOPEN => "Reopen closed tab",
        CLOSE => "Close tab",
        CLOSE_PRIVATE => "Close all private tabs",
        NEXT => "Next tab",
        PREVIOUS => "Previous tab",
        MOVE_LEFT => "Move tab back",
        MOVE_RIGHT => "Move tab forward",
        SELECT => "First tab",
        28 => "Last tab",
        PIN if active(|t| t.pinned) == Some(true) => "Unpin tab",
        PIN => "Pin tab",
        GROUP_NEW => "New group with this tab",
        GROUP_LEAVE => "Remove tab from its group",
        GROUP_RENAME => "Name this group...",
        GROUP_TOGGLE => "Collapse or expand this group",
        GROUP_END => "Ungroup these tabs",
        SPLIT => "Split screen with the next tab",
        SPLIT_END => "End split screen",
        OTHER_PANE => "Go to the other page of the split screen",
        VERTICAL if state(|s| s.prefs.vertical_tabs) => "Show tabs at the top",
        VERTICAL => "Show tabs at the side",
        BACK => "Back",
        FORWARD => "Forward",
        RELOAD => "Reload or stop",
        HOME => "Home",
        ADDRESS => "Go to the address field",
        NEXT_AREA => "Go to the next part of the window",
        PREVIOUS_AREA => "Go to the previous part of the window",
        FIND => "Find in page",
        ZOOM_IN => "Zoom: larger",
        ZOOM_OUT => "Zoom: smaller",
        ZOOM_RESET => "Zoom: reset",
        PRINT => "Print...",
        BOOKMARK => "Bookmark this page, or remove the bookmark",
        BOOKMARKS => "Bookmarks",
        HISTORY => "History",
        DOWNLOADS => "Downloads",
        SETTINGS => "Settings",
        SITES => "Site settings",
        PRIVACY => "Privacy report",
        INSPECT => "Inspect requests",
        PALETTE => "All commands...",
        ENGINES => "Search engines",
        PROFILES => "Profiles",
        RESOURCES => "Memory and processor use",
        UNLOAD => "Unload the other tabs",
        LIMIT if shield::settings(|s| s.limit_fingerprinting) => {
            "Let pages read canvases and use 3D graphics, after a restart"
        }
        LIMIT => "Block reading canvases and 3D graphics, after a restart",
        IMPORT => "Import bookmarks...",
        EXPORT => "Export bookmarks...",
        SAVE_HISTORY if state(|s| s.prefs.save_history) => "Stop saving history and downloads",
        SAVE_HISTORY => "Save history and downloads",
        CHECK_UPDATES if state(|s| s.prefs.check_updates) => {
            "Stop looking for new versions every day"
        }
        CHECK_UPDATES => "Look for new versions every day",
        UPDATE => "Update filter lists now",
        EDIT => "Edit custom rules",
        RELOAD_RULES => "Reload custom rules",
        CLEAR_SITE => "Delete the data of this site",
        CLEAR_COOKIES => "Delete the cookies of all sites...",
        CLEAR_CACHE => "Delete cached files",
        CLEAR_HOUR => "Delete the history of the last hour",
        CLEAR_HISTORY => "Delete the whole history...",
        CLEAR_DOWNLOADS => "Clear the download list",
        FORGET_CLOSED => "Forget closed tabs",
        CLEAR_ALL => "Delete everything, then close...",
        _ => "",
    };
    match id {
        VERSION => update::name(),
        WEBRTC..=238 => format!("WebRTC: {}", WEBRTC_CHOICES[(id - WEBRTC) as usize].1),
        DNS..=241 => format!("DNS: {}", DNS_CHOICES[(id - DNS) as usize].1),
        SLEEP..=258 => format!(
            "Tabs in the background: {}",
            SLEEP_CHOICES[(id - SLEEP) as usize].1
        ),
        AT_ONCE..=266 => format!(
            "Downloads at the same time: {}",
            AT_ONCE_CHOICES[(id - AT_ONCE) as usize].1
        ),
        DNS_SERVER..=244 => {
            let (name, url) = DNS_SERVERS[(id - DNS_SERVER) as usize];
            format!("Secure DNS server: {name}, {url}")
        }
        PERMISSION..=254 => {
            let at = (id - PERMISSION) as usize;
            let refused = shield::settings(|s| s.refuses(Permission::ALL[at]));
            let change = match (refused, Permission::ALL[at]) {
                (false, _) => "block for all sites",
                (true, Permission::Sensors) => "allow for all sites",
                (true, _) => "let sites ask",
            };
            format!("{}: {change}", PERMISSIONS[at])
        }
        THEME..=183 => format!("Theme: {}", THEMES[(id - THEME) as usize].1),
        SITE..=34 | ALL..=38 => {
            let at = ((id - SITE) % 4) as usize;
            let (feature, what) = (Feature::ALL[at], PROTECTIONS[at]);
            let (on, place) = if id >= ALL {
                (shield::is_on(feature), "all sites".into())
            } else {
                let site = site().unwrap_or_default();
                let private = active(|t| t.private) == Some(true);
                (shield::active(feature, &site, private), site)
            };
            format!("{what}: turn {} for {place}", if on { "off" } else { "on" })
        }
        _ => fixed.into(),
    }
}

/// The keys of a command, as in "Ctrl+Shift+T".
pub fn keys(id: i32) -> Option<String> {
    let (_, key, shift, ctrl, alt) = SHORTCUTS.into_iter().find(|s| s.0 == id)?;
    let mut text = String::new();
    for (pressed, name) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
        if pressed != 0 {
            text.push_str(name);
        }
    }
    text.push_str(&match key {
        9 => "Tab".into(),
        33 => "Page Up".into(),
        34 => "Page Down".into(),
        36 => "Home".into(),
        37 => "Left".into(),
        39 => "Right".into(),
        112..=123 => format!("F{}", key - 111),
        187 => "Plus".into(),
        189 => "Minus".into(),
        _ => char::from(key as u8).to_string(),
    });
    Some(text)
}

pub fn list() -> impl Iterator<Item = i32> {
    LISTED.iter().copied().filter(|id| available(*id))
}
