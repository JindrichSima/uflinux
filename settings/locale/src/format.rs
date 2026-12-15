//! Cached ICU formatters. Keep preview formatting separate from process locale changes.
use std::{
    cell::RefCell,
    ffi::{CString, c_char, c_void},
    sync::OnceLock,
};

unsafe extern "C" {
    fn uf_format_open(id: *const c_char, kind: i32, wall: i32) -> *mut c_void;
    fn uf_format_close(fmt: *mut c_void, kind: i32);
    fn uf_format(fmt: *mut c_void, kind: i32, value: f64, out: *mut c_char, capacity: i32) -> i32;
}
struct Formatter(*mut c_void, i32);
impl Drop for Formatter {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this is the unique owner of the matching ICU handle.
            unsafe { uf_format_close(self.0, self.1) }
        }
    }
}
thread_local! {
    static CACHE:RefCell<[Option<(String,Formatter)>; 10]> = const {RefCell::new([const {None};10])};
}
pub fn session(category: &str) -> &'static str {
    static DATE: OnceLock<String> = OnceLock::new();
    static NUM: OnceLock<String> = OnceLock::new();
    let cell = if category == "LC_TIME" { &DATE } else { &NUM };
    cell.get_or_init(|| {
        ["LC_ALL", "UFLINUX_REGIONAL_LOCALE", category, "LANG"]
            .into_iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    })
}
pub fn render(locale: &str, kind: i32, value: f64) -> Option<String> {
    render_at(locale, kind, value, false)
}
fn render_at(locale: &str, kind: i32, value: f64, wall: bool) -> Option<String> {
    if !(0..if wall { 3 } else { 7 }).contains(&kind) {
        return None;
    }
    let id = locale.split('.').next()?;
    if matches!(id, "C" | "POSIX" | "") {
        return None;
    }
    CACHE.with_borrow_mut(|cache| {
        let slot = cache.get_mut(kind as usize + if wall { 7 } else { 0 })?;
        if slot.as_ref().is_none_or(|(s, _)| s != id) {
            let name = CString::new(id).ok()?;
            // SAFETY: NUL terminated locale name lives through the call.
            let handle = unsafe { uf_format_open(name.as_ptr(), kind, i32::from(wall)) };
            *slot = Some((id.to_owned(), Formatter(handle, kind)));
        }
        let fmt = &slot.as_ref()?.1;
        if fmt.0.is_null() {
            return None;
        }
        let mut buf = [0u8; 768];
        // SAFETY: the handle is confined to this thread and the output is bounded.
        let n = unsafe {
            uf_format(
                fmt.0,
                kind,
                value,
                buf.as_mut_ptr().cast(),
                buf.len() as i32,
            )
        };
        (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
    })
}
/// GLib already resolved the time zone, including live time zone changes.
/// Format the resulting civil time in UTC to avoid a second zone conversion.
pub fn wall_time(seconds: i64, offset_micros: i64, style: i32) -> Option<String> {
    render_at(
        session("LC_TIME"),
        style,
        (seconds + offset_micros / 1_000_000) as f64,
        true,
    )
}
pub fn number(value: f64, digits: usize) -> String {
    render(session("LC_NUMERIC"), 3 + digits as i32, value)
        .unwrap_or_else(|| format!("{value:.digits$}"))
}
