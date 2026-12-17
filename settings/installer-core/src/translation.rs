use std::{cell::RefCell, fs::File};
use uflinux_locale::Language;

// The entry point fixes the catalog before starting the UI or any worker.
static SETUP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub fn use_setup_catalog() {
    SETUP
        .set(true)
        .expect("setup must initialize before locale lookup");
}

pub fn setup_process() -> bool {
    *SETUP.get_or_init(|| false)
}

pub fn catalog_domain() -> &'static str {
    if setup_process() {
        "uflinux-oobe"
    } else {
        "uflinux-installer"
    }
}

// Both frontends can change languages while workers are running. Never mutate
// the process locale here. Retain only the current catalog on the UI thread.
thread_local! {
    static CURRENT: RefCell<Option<(Language, Vec<gettext::Catalog>)>> = const { RefCell::new(None) };
}

pub fn translate(text: &str, language: Language) -> String {
    if text.is_empty() {
        return String::new();
    }
    CURRENT.with_borrow_mut(|slot| {
        if slot.as_ref().map(|(l, _)| *l) != Some(language) {
            let catalog = language
                .catalogs(catalog_domain())
                .chain(language.catalogs("uflinux-settings"))
                .filter_map(|path| File::open(path).ok())
                .filter_map(|file| gettext::Catalog::parse(file).ok())
                .collect();
            *slot = Some((language, catalog));
        }
        slot.as_ref()
            .unwrap()
            .1
            .iter()
            .map(|catalog| catalog.gettext(text))
            .find(|translation| *translation != text)
            .unwrap_or(text)
            .to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_and_fallback() {
        let en = Language::from_code("en");
        let cs = Language::from_code("cs");
        assert_eq!(Language::from_code("missing"), en);
        assert_eq!(translate("Install", en), "Install");
        let unknown = "Unknown backend message";
        assert_eq!(translate(unknown, cs), unknown);
        if option_env!("LOCALEDIR").is_some() {
            assert_eq!(translate("Install", cs), "Instalovat");
        }
        assert_eq!(translate("Install", en), "Install");
    }
}
