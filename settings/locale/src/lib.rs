//! Shared by Settings and both installers. No GTK or session bus dependency.
pub mod format;
use serde::{Deserialize, Serialize};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::Path,
    sync::OnceLock,
};
unsafe extern "C" {
    fn uf_locale(i: i32) -> *const c_char;
    fn uf_name(id: *const c_char, display: *const c_char, out: *mut c_char, cap: i32) -> i32;
    fn uf_fold(s: *const c_char, out: *mut c_char, cap: i32) -> i32;
    fn uf_keyboard(layout: *const c_char, variant: *const c_char) -> *mut c_void;
    fn uf_key(state: *mut c_void, code: u32, pressed: i32, out: *mut c_char, cap: i32) -> i32;
    fn xkb_state_unref(state: *mut c_void);
}
fn text<const N: usize>(f: impl FnOnce(*mut c_char, i32) -> i32) -> String {
    let mut buf = [0u8; N];
    let len = f(buf.as_mut_ptr().cast(), N as i32);
    String::from_utf8_lossy(buf.get(..len as usize).unwrap_or_default()).into_owned()
}
pub fn fold(s: &str) -> String {
    let lower = s.to_lowercase();
    let Ok(c) = CString::new(lower.as_bytes()) else {
        return lower;
    };
    // SAFETY: NUL terminated input and bounded output.
    let t = text::<4096>(|out, n| unsafe { uf_fold(c.as_ptr(), out, n) });
    if t.is_empty() { lower } else { t }
}
pub fn base(id: &str) -> &str {
    id.split('.').next().unwrap_or(id)
}
pub fn name(id: &str, display: &str) -> String {
    let (Ok(a), Ok(b)) = (CString::new(base(id)), CString::new(base(display))) else {
        return id.into();
    };
    // SAFETY: inputs remain valid during this synchronous call.
    let s = text::<1024>(|out, n| unsafe { uf_name(a.as_ptr(), b.as_ptr(), out, n) });
    if s.is_empty() { id.to_owned() } else { s }
}
fn territory(id: &str) -> &str {
    base(id).rsplit('_').next().unwrap_or_default()
}
pub fn flag(id: &str) -> String {
    let code = territory(id);
    if code.len() != 2 || !code.bytes().all(|c| c.is_ascii_uppercase()) {
        return "🌐".into();
    }
    code.bytes()
        .filter_map(|c| char::from_u32(0x1f1e6 + (c - b'A') as u32))
        .collect()
}
fn locales() -> &'static [String] {
    static IDS: OnceLock<Vec<String>> = OnceLock::new();
    IDS.get_or_init(|| {
        let mut ids = vec!["en_US.UTF-8".into(), "cs_CZ.UTF-8".into()];
        for i in 0.. {
            // SAFETY: ICU returns a process-lifetime string or null at the end.
            let ptr = unsafe { uf_locale(i) };
            if ptr.is_null() {
                break;
            }
            let Ok(s) = unsafe { CStr::from_ptr(ptr) }.to_str() else {
                continue;
            };
            let region = territory(s);
            if s.contains('_')
                && (region.len() == 2 && region.bytes().all(|c| c.is_ascii_uppercase())
                    || region.len() == 3 && region.bytes().all(|c| c.is_ascii_digit()))
            {
                ids.push(format!("{s}.UTF-8"))
            }
        }
        ids.sort();
        ids.dedup();
        ids
    })
}
fn display_locales() -> impl Iterator<Item = [&'static str; 4]> {
    include_str!("../display-locales.tsv")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some([
                fields.next()?,
                fields.next()?,
                fields.next()?,
                fields.next()?,
            ])
        })
}

fn display_locale(input: &str) -> Option<[&'static str; 4]> {
    display_locales().find(|[code, locale, tag, _]| {
        [*code, *locale, *tag]
            .iter()
            .any(|id| id.eq_ignore_ascii_case(input))
    })
}

pub fn valid(id: &str) -> bool {
    locales().binary_search_by(|s| s.as_str().cmp(id)).is_ok()
        || display_locale(id).is_some_and(|[_, locale, _, _]| id == locale)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    pub locale: &'static str,
    pub code: &'static str,
}
impl Language {
    pub fn from_code(input: &str) -> Self {
        if let Some([_, locale, _, _]) = display_locale(input) {
            return Self {
                locale,
                code: base(locale).split('_').next().unwrap_or("en"),
            };
        }
        let id = base(input).replace('-', "_");
        let id = match id.as_str() {
            "en" => "en_US",
            "cs" => "cs_CZ",
            _ => &id,
        };
        let locale = locales()
            .iter()
            .find(|s| base(s) == id)
            .or_else(|| {
                // ICU can include a script subtag omitted by POSIX locales (zh_CN).
                let (language, region) = id.split_once('_')?;
                locales()
                    .iter()
                    .find(|s| s.split('_').next() == Some(language) && territory(s) == region)
            })
            .or_else(|| locales().iter().find(|s| s.split('_').next() == Some(id)))
            .map(String::as_str)
            .unwrap_or("en_US.UTF-8");
        Self {
            locale,
            code: base(locale).split('_').next().unwrap_or("en"),
        }
    }
    pub fn session() -> Self {
        ["UFLINUX_DISPLAY_LOCALE", "LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|s| !s.is_empty())
            .map_or_else(|| Self::from_code("en"), |s| Self::from_code(&s))
    }
    pub fn native(self) -> String {
        display_locale(self.locale)
            .map_or_else(|| name(self.locale, self.locale), |row| row[3].into())
    }
    pub fn catalog_codes(self) -> Vec<&'static str> {
        let full = base(self.locale);
        match display_locale(self.locale).map(|row| row[0]) {
            Some(code @ ("be@latin" | "sr@latin" | "uz@cyrillic")) => vec![code],
            Some("zh_CN") => vec!["zh_CN", "zh"],
            Some("zh_HK") => vec!["zh_HK", "zh_TW"],
            Some("zh_TW") => vec!["zh_TW"],
            Some(code @ ("ca@valencia" | "sr@ije")) => vec![code, self.code],
            _ if full == self.code => vec![full],
            _ => vec![full, self.code],
        }
    }
    pub fn catalogs(self, domain: &str) -> impl Iterator<Item = std::path::PathBuf> + '_ {
        let root = Path::new(option_env!("LOCALEDIR").unwrap_or("/usr/share/locale"));
        let filename = format!("{domain}.mo");
        self.catalog_codes()
            .into_iter()
            .map(move |code| root.join(code).join("LC_MESSAGES").join(&filename))
            .filter(|path| path.is_file())
    }
    pub fn catalog(self, domain: &str) -> Option<std::path::PathBuf> {
        self.catalogs(domain).next()
    }
    pub fn fallback(self, domain: &str) -> bool {
        self.code != "en" && self.catalog(domain).is_none()
    }
}
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub locale: String,
    /// Empty means inherit; "auto" follows the selected display locale.
    pub region: String,
    pub keyboard: String,
    pub variant: String,
}
impl Preferences {
    pub fn system() -> Self {
        let read = |path| {
            std::fs::read_to_string(path)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let mut p = Self {
            locale: read("/etc/uflinux-locale"),
            region: read("/etc/uflinux-region"),
            ..Default::default()
        };
        if p.locale.is_empty() {
            p.locale = Language::session().locale.into()
        }
        if p.region.is_empty() {
            p.region = "auto".into()
        }
        for line in read("/etc/uflinux-keyboard").lines() {
            if let Some(v) = line.strip_prefix("XKB_DEFAULT_LAYOUT=") {
                p.keyboard = v.into()
            }
            if let Some(v) = line.strip_prefix("XKB_DEFAULT_VARIANT=") {
                p.variant = v.into()
            }
        }
        if p.keyboard.is_empty() {
            p.keyboard = "us".into()
        }
        p
    }
    pub fn effective(&self, system: &Self) -> Self {
        let mut p = self.clone();
        if p.locale.is_empty() {
            p.locale = system.locale.clone()
        }
        if p.region.is_empty() {
            p.region = system.region.clone()
        }
        if p.keyboard.is_empty() {
            p.keyboard = system.keyboard.clone();
            p.variant = system.variant.clone()
        }
        p
    }
    pub fn formats(&self) -> &str {
        if matches!(self.region.as_str(), "" | "auto") {
            &self.locale
        } else {
            &self.region
        }
    }
    pub fn keyboard_id(&self) -> String {
        if self.variant.is_empty() {
            self.keyboard.clone()
        } else {
            format!("{}:{}", self.keyboard, self.variant)
        }
    }
    pub fn validate(&self) -> bool {
        (self.locale.is_empty() || valid(&self.locale))
            && (matches!(self.region.as_str(), "" | "auto") || valid(&self.region))
            && if self.keyboard.is_empty() {
                self.variant.is_empty()
            } else {
                valid_keyboard(&self.keyboard, &self.variant)
            }
    }
    pub fn select(&mut self, kind: Kind, id: &str) {
        match kind {
            Kind::Display => {
                self.locale = id.into();
                if self.region.is_empty() {
                    self.region = "auto".into()
                }
            }
            Kind::Region => self.region = id.into(),
            Kind::Keyboard => {
                let (k, v) = id.split_once(':').unwrap_or((id, ""));
                self.keyboard = k.into();
                self.variant = v.into()
            }
        }
    }
    pub fn selected(&self, kind: Kind) -> String {
        match kind {
            Kind::Display => self.locale.clone(),
            Kind::Region => self.region.clone(),
            Kind::Keyboard => self.keyboard_id(),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Display,
    Region,
    Keyboard,
}
pub struct Choice {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub flag: String,
    search: String,
}
impl Choice {
    pub fn matches(&self, query: &str) -> bool {
        query.split_whitespace().all(|q| self.search.contains(q))
    }
    fn new(id: String, title: String, detail: String, flag: String, aliases: &str) -> Self {
        let search = fold(&format!("{id} {title} {detail} {aliases}"));
        Self {
            id,
            title,
            detail,
            flag,
            search,
        }
    }
}
fn keyboards() -> &'static [(String, String)] {
    static ROWS: OnceLock<Vec<(String, String)>> = OnceLock::new();
    ROWS.get_or_init(load_keyboards)
}
fn load_keyboards() -> Vec<(String, String)> {
    let data = std::fs::read_to_string("/usr/share/X11/xkb/rules/base.lst").unwrap_or_default();
    let mut section = "";
    let mut rows = Vec::new();
    for line in data.lines().map(str::trim) {
        if let Some(s) = line.strip_prefix('!') {
            section = s.trim();
            continue;
        }
        let Some((id, label)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        match section {
            "layout" => rows.push((id.into(), label.trim().into())),
            "variant" => {
                if let Some((layout, title)) = label.trim().split_once(':') {
                    rows.push((format!("{layout}:{id}"), title.trim().into()))
                }
            }
            _ => (),
        }
    }
    if rows.is_empty() {
        rows = vec![
            ("us".into(), "English (US)".into()),
            ("cz".into(), "Czech".into()),
        ]
    }
    rows
}
pub fn valid_keyboard(layout: &str, variant: &str) -> bool {
    if layout.is_empty()
        || [layout, variant].iter().any(|id| {
            id.len() > 64
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        })
    {
        return false;
    }
    let id = if variant.is_empty() {
        layout.into()
    } else {
        format!("{layout}:{variant}")
    };
    keyboards().iter().any(|p| p.0 == id) && Keyboard::new(layout, variant).is_some()
}
// Dialog language can change independently of the session locale in both installers.
// Keep just the current XKB catalog and continue indexing English aliases.
fn keyboard_text(label: &str, language: Language) -> String {
    thread_local! {
        static CATALOG:std::cell::RefCell<Option<(Language,Option<gettext::Catalog>)>>=const{std::cell::RefCell::new(None)};
    }
    CATALOG.with_borrow_mut(|cache| {
        if cache.as_ref().map(|(lang, _)| *lang) != Some(language) {
            let path = Path::new("/usr/share/locale")
                .join(language.code)
                .join("LC_MESSAGES/xkeyboard-config.mo");
            let catalog = std::fs::File::open(path)
                .ok()
                .and_then(|f| gettext::Catalog::parse(f).ok());
            *cache = Some((language, catalog));
        }
        cache
            .as_ref()
            .and_then(|(_, cat)| cat.as_ref())
            .map_or_else(|| label.to_owned(), |c| c.gettext(label).to_owned())
    })
}

pub fn keyboard_name(id: &str, display: &str) -> String {
    keyboards().iter().find(|p| p.0 == id).map_or_else(
        || id.into(),
        |p| keyboard_text(&p.1, Language::from_code(display)),
    )
}
pub fn keyboard_flag(id: &str) -> String {
    let layout = id.split(':').next().unwrap_or_default();
    flag(&layout.to_ascii_uppercase())
}
pub fn choices(kind: Kind, display: &str, current: &str, follow: &str) -> Vec<Choice> {
    let mut rows: Vec<_> = if kind == Kind::Keyboard {
        let language = Language::from_code(display);
        keyboards()
            .iter()
            .map(|(id, label)| {
                let country = id
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_uppercase();
                let aliases = if country.len() == 2 {
                    name(&format!("en_{country}"), display)
                } else {
                    String::new()
                };
                Choice::new(
                    id.clone(),
                    keyboard_text(label, language),
                    id.clone(),
                    keyboard_flag(id),
                    &format!("{aliases} {label}"),
                )
            })
            .collect()
    } else if kind == Kind::Display {
        let regional_english = valid(current) && base(current).split('_').next() == Some("en");
        let mut rows: Vec<_> = display_locales()
            .map(|[code, locale, _, native]| {
                let locale = if code == "en" && regional_english {
                    current
                } else {
                    locale
                };
                Choice::new(
                    locale.into(),
                    native.into(),
                    code.into(),
                    flag(locale),
                    &name(locale, "en"),
                )
            })
            .collect();
        if valid(current) && !rows.iter().any(|row| row.id == current) {
            rows.push(Choice::new(
                current.into(),
                name(current, current),
                base(current).into(),
                flag(current),
                &name(current, "en"),
            ));
        }
        rows
    } else {
        locales()
            .iter()
            .map(|id| {
                let native = name(id, id);
                let translated = name(id, display);
                let (title, other) = if kind == Kind::Region {
                    (translated, native)
                } else {
                    (native, translated)
                };
                let detail = if title == other {
                    base(id).to_string()
                } else {
                    format!("{other} · {}", base(id))
                };
                Choice::new(id.clone(), title, detail, flag(id), &name(id, "en"))
            })
            .collect()
    };
    rows.sort_by_cached_key(|r| (r.id != current, fold(&r.title)));
    if kind == Kind::Region {
        rows.insert(
            0,
            Choice::new("auto".into(), follow.into(), String::new(), "🌐".into(), ""),
        )
    }
    rows
}
pub struct Keyboard(*mut c_void);
impl Keyboard {
    pub fn new(layout: &str, variant: &str) -> Option<Self> {
        let (l, v) = (CString::new(layout).ok()?, CString::new(variant).ok()?);
        // SAFETY: names live through the call and the resulting state is uniquely owned.
        let p = unsafe { uf_keyboard(l.as_ptr(), v.as_ptr()) };
        (!p.is_null()).then_some(Self(p))
    }
    pub fn key(&mut self, code: u32, pressed: bool) -> String {
        // SAFETY: unique live state and bounded output.
        text::<64>(|buf, n| unsafe { uf_key(self.0, code, pressed as i32, buf, n) })
    }
}
impl Drop for Keyboard {
    fn drop(&mut self) {
        // SAFETY: release exactly one state reference.
        unsafe { xkb_state_unref(self.0) }
    }
}
pub fn preview(id: &str) -> [String; 4] {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    [(5, 1234567.89), (1, now), (2, now), (0, now)]
        .map(|(kind, n)| format::render(id, kind, n).unwrap_or_else(|| "—".into()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locales_and_search() {
        assert!(valid("de_DE.UTF-8") && valid("cs_CZ.UTF-8"));
        assert!(!valid("../bad"));
        assert_eq!(flag("cs_CZ.UTF-8"), "🇨🇿");
        let rows = choices(Kind::Display, "en", "en_US.UTF-8", "");
        assert!(rows.len() > 100);
        let cs = rows.iter().find(|r| r.id == "cs_CZ.UTF-8").unwrap();
        for q in ["cestina", "czech", "cs_cz"] {
            assert!(cs.matches(q))
        }
        assert!(preview("cs_CZ.UTF-8")[0].ends_with(",89"));
        assert_eq!(preview("en_US.UTF-8")[0], "1,234,567.89");
    }
    #[test]
    fn supported_variants_retain_their_catalogs() {
        assert_eq!(Language::from_code("sr-Latn").catalog_codes(), ["sr@latin"]);
        assert_eq!(
            Language::from_code("ca_ES.UTF-8@valencia").catalog_codes(),
            ["ca@valencia", "ca"]
        );
        assert_eq!(Language::from_code("pt").locale, "pt_PT.UTF-8");
        assert_eq!(Language::from_code("pt-BR").locale, "pt_BR.UTF-8");
        let rows = choices(Kind::Display, "en", "en_GB.UTF-8", "");
        assert_eq!(
            rows.iter()
                .filter(|row| row.detail.starts_with("en"))
                .count(),
            1
        );
        assert!(
            rows.iter()
                .any(|row| row.detail == "en" && row.id == "en_GB.UTF-8")
        );
        assert!(!rows.iter().any(|row| row.detail == "nhn"));
    }
    #[test]
    fn overrides_and_fallback() {
        let defaults = Preferences {
            locale: "en_US.UTF-8".into(),
            region: "auto".into(),
            keyboard: "us".into(),
            variant: "intl".into(),
        };
        let mut p = Preferences::default();
        assert_eq!(p.effective(&defaults), defaults);
        p.select(Kind::Display, "cs_CZ.UTF-8");
        assert_eq!(p.effective(&defaults).formats(), "cs_CZ.UTF-8");
        p.select(Kind::Region, "en_GB.UTF-8");
        p.select(Kind::Display, "de_DE.UTF-8");
        assert_eq!(p.formats(), "en_GB.UTF-8");
        assert!(p.validate());
        p.region = "bad\nLC_ALL=C".into();
        assert!(!p.validate());
        assert_eq!(Language::from_code("zh_CN.UTF-8").code, "zh");
    }
    #[test]
    fn xkb() {
        assert!(valid_keyboard("us", "") && valid_keyboard("cz", "qwerty"));
        assert!(!valid_keyboard("us", "does-not-exist"));
        assert!(!valid_keyboard("us\n", ""));
        assert_eq!(Keyboard::new("us", "").unwrap().key(29, true), "y");
    }
}
pub fn suggest_keyboard(locale: &str) -> String {
    let layout = territory(locale).to_ascii_lowercase();
    if keyboards().iter().any(|r| r.0 == layout) {
        layout
    } else {
        "us".into()
    }
}
