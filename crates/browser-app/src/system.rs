//! Settings of Windows and the colors of the title bar. The processes of the
//! pages load this library too and should not get these parts of Windows, so
//! they are looked up when the window needs them.

use browser_glass::Rgb;
use cef::{ImplWindow, Window, sys};
use std::{
    cell::Cell,
    ffi::{CStr, c_char, c_void},
    mem::transmute,
    ptr::{self, NonNull},
};

/// How the user wants windows to look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    /// Plain colors and clear edges instead of glass.
    pub solid: bool,
    /// Colors change at once.
    pub still: bool,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// None if this version of Windows does not have the function.
fn find(library: &str, name: &CStr) -> Option<NonNull<c_void>> {
    // SAFETY: The name ends with a zero and lives longer than the call.
    unsafe { look_up(library, name.as_ptr()) }
}

/// # Safety
/// `name` is a text that ends with a zero, or the number of a function without
/// a name.
unsafe fn look_up(library: &str, name: *const c_char) -> Option<NonNull<c_void>> {
    const ONLY_FROM_WINDOWS: u32 = 0x800;
    let library = wide(library);
    // SAFETY: The name of the library ends with a zero and lives longer than
    // the call. It is never released, so the function stays where it is.
    unsafe {
        let library = LoadLibraryExW(library.as_ptr(), ptr::null_mut(), ONLY_FROM_WINDOWS);
        if library.is_null() {
            return None;
        }
        NonNull::new(GetProcAddress(library, name))
    }
}

pub fn effects() -> Effects {
    // Test them without changing the settings of the computer.
    if cfg!(debug_assertions)
        && let Ok(names) = std::env::var("KNOWHERE_TEST_EFFECTS")
    {
        return Effects {
            solid: names.contains("solid"),
            still: names.contains("still"),
        };
    }
    let (contrast, moves) = parameters();
    Effects {
        solid: contrast || !transparent(),
        still: !moves,
    }
}

/// Whether colors with a high contrast and whether animations are on.
fn parameters() -> (bool, bool) {
    type Ask = unsafe extern "system" fn(u32, u32, *mut c_void, u32) -> i32;
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    const GET_HIGH_CONTRAST: u32 = 0x42;
    const GET_ANIMATIONS: u32 = 0x1042;
    let mut contrast = HighContrast {
        size: size_of::<HighContrast>() as u32,
        flags: 0,
        scheme: ptr::null_mut(),
    };
    let mut moves = 1i32;
    if let Some(ask) = find("user32.dll", c"SystemParametersInfoW") {
        // SAFETY: The function has this type. The first question fills a
        // structure of the given size, the second one a 32-bit value.
        unsafe {
            let ask = transmute::<NonNull<c_void>, Ask>(ask);
            ask(
                GET_HIGH_CONTRAST,
                contrast.size,
                (&raw mut contrast).cast(),
                0,
            );
            ask(GET_ANIMATIONS, 0, (&raw mut moves).cast(), 0);
        }
    }
    (contrast.flags & 1 != 0, moves != 0)
}

/// The switch for transparency in the settings of Windows.
fn transparent() -> bool {
    type Read = unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        *const u16,
        u32,
        *mut u32,
        *mut c_void,
        *mut u32,
    ) -> i32;
    const CURRENT_USER: *mut c_void = 0x8000_0001_u32 as i32 as isize as *mut c_void;
    const ONLY_NUMBERS: u32 = 0x10;
    let Some(read) = find("advapi32.dll", c"RegGetValueW") else {
        return true;
    };
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("EnableTransparency");
    let (mut value, mut size) = (1u32, 4u32);
    // SAFETY: The function has this type and writes at most `size` bytes. Both
    // names end with a zero.
    let result = unsafe {
        transmute::<NonNull<c_void>, Read>(read)(
            CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            ONLY_NUMBERS,
            ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    result != 0 || value != 0
}

/// Windows 10 only knows the first of these attributes and keeps its colors.
pub fn title_bar(w: &Window, dark: bool, caption: Rgb, border: Rgb, text: Rgb) {
    type Set = unsafe extern "system" fn(sys::HWND, u32, *const c_void, u32) -> i32;
    const DARK: u32 = 20;
    const BORDER: u32 = 34;
    const CAPTION: u32 = 35;
    const TEXT: u32 = 36;
    let Some(set) = find("dwmapi.dll", c"DwmSetWindowAttribute") else {
        return;
    };
    let color = |c: Rgb| {
        let [_, r, g, b] = c.argb().to_be_bytes();
        u32::from_le_bytes([r, g, b, 0])
    };
    let window = w.window_handle();
    for (attribute, value) in [
        (DARK, u32::from(dark)),
        (CAPTION, color(caption)),
        (BORDER, color(border)),
        (TEXT, color(text)),
    ] {
        // SAFETY: The function has this type and reads four bytes. The window
        // exists while CEF gives its handle.
        unsafe {
            transmute::<NonNull<c_void>, Set>(set)(window, attribute, (&raw const value).cast(), 4);
        }
    }
}

/// Whether the parts that Windows draws, such as scroll bars, are dark. None
/// follows the setting of Windows. Chromium turns this on for itself, with the
/// same function without a name.
pub fn app_mode(dark: Option<bool>) {
    type Set = unsafe extern "system" fn(i32) -> i32;
    const SET_PREFERRED_APP_MODE: usize = 135;
    // The number belonged to another function before Windows 10 1903.
    if build() < 18362 {
        return;
    }
    let mode = match dark {
        None => 1,
        Some(true) => 2,
        Some(false) => 3,
    };
    // SAFETY: The number is small enough for a function without a name, which
    // has this type in these versions of Windows.
    unsafe {
        let name = ptr::without_provenance(SET_PREFERRED_APP_MODE);
        if let Some(set) = look_up("uxtheme.dll", name) {
            transmute::<NonNull<c_void>, Set>(set)(mode);
        }
    }
}

/// Zero if Windows does not tell its version.
fn build() -> u32 {
    type Ask = unsafe extern "system" fn(*mut Version) -> i32;
    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    let mut version = Version {
        size: size_of::<Version>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    if let Some(ask) = find("ntdll.dll", c"RtlGetVersion") {
        // SAFETY: The function has this type and fills a structure of the given
        // size.
        unsafe {
            transmute::<NonNull<c_void>, Ask>(ask)(&mut version);
        }
    }
    version.build
}

/// The icon of the program, in exactly the sizes that Windows shows. CEF only
/// takes one size and lets Windows enlarge it.
pub fn icon(w: &Window) {
    type Dpi = unsafe extern "system" fn(sys::HWND) -> u32;
    type Metric = unsafe extern "system" fn(i32, u32) -> i32;
    type Create = unsafe extern "system" fn(*const u8, u32, i32, u32, i32, i32, u32) -> *mut c_void;
    type Send = unsafe extern "system" fn(sys::HWND, u32, usize, isize) -> isize;
    type Destroy = unsafe extern "system" fn(*mut c_void) -> i32;
    thread_local! {
        static SHOWN: Cell<[(i32, *mut c_void); 2]> = const { Cell::new([(0, ptr::null_mut()); 2]) };
    }
    const FILE: &[u8] = include_bytes!("../../../packaging/app.ico");
    const SET_ICON: u32 = 0x80;
    const FORMAT: u32 = 0x3_0000;
    // The width of a small icon and of a large one.
    const WIDTHS: [i32; 2] = [49, 11];
    let user = |name| find("user32.dll", name);
    let (Some(dpi), Some(metric), Some(create), Some(send), Some(destroy)) = (
        user(c"GetDpiForWindow"),
        user(c"GetSystemMetricsForDpi"),
        user(c"CreateIconFromResourceEx"),
        user(c"SendMessageW"),
        user(c"DestroyIcon"),
    ) else {
        return;
    };
    let window = w.window_handle();
    let mut shown = SHOWN.get();
    for (which, (shown, width)) in shown.iter_mut().zip(WIDTHS).enumerate() {
        // SAFETY: The functions have these types, and the window exists while
        // CEF gives its handle. The data of the icon has the given length. The
        // old icon is ours and the window does not use it any more.
        unsafe {
            let dpi = transmute::<NonNull<c_void>, Dpi>(dpi)(window);
            let size = transmute::<NonNull<c_void>, Metric>(metric)(width, dpi);
            if size <= 0 || size == shown.0 {
                continue;
            }
            let Some(data) = entry(FILE, size as u32) else {
                continue;
            };
            let create = transmute::<NonNull<c_void>, Create>(create);
            let icon = create(data.as_ptr(), data.len() as u32, 1, FORMAT, size, size, 0);
            if icon.is_null() {
                continue;
            }
            transmute::<NonNull<c_void>, Send>(send)(window, SET_ICON, which, icon as isize);
            if !shown.1.is_null() {
                transmute::<NonNull<c_void>, Destroy>(destroy)(shown.1);
            }
            *shown = (size, icon);
        }
    }
    SHOWN.set(shown);
}

/// The smallest picture of an icon file with at least this width, or the
/// largest one.
fn entry(file: &[u8], size: u32) -> Option<&[u8]> {
    let count = u16::from_le_bytes(file.get(4..6)?.try_into().ok()?);
    let entries = file.get(6..)?.chunks_exact(16).take(count.into());
    // A zero stands for 256.
    let width = |e: &&[u8]| (u32::from(e[0]) + 255) % 256 + 1;
    let best = entries
        .clone()
        .filter(|e| width(e) >= size)
        .min_by_key(width)
        .or_else(|| entries.max_by_key(width))?;
    let number =
        |at: usize| Some(u32::from_le_bytes(best.get(at..at + 4)?.try_into().ok()?) as usize);
    let (length, start) = (number(8)?, number(12)?);
    file.get(start..start.checked_add(length)?)
}
