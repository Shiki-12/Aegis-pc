//! Lightweight runtime internationalization (`en-US` default / `id-ID` Natural Tech Indonesian)
//! for all Rust-originated strings: System Tray menu, toast notifications, plain-language
//! hardware/crash/driver translators, and remote control responses.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En = 0,
    Id = 1,
}

impl Lang {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "en" | "en-us" => Ok(Self::En),
            "id" | "id-id" => Ok(Self::Id),
            other => Err(format!("Unsupported language code: {other}")),
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Id => "id",
        }
    }

    pub fn is_id(self) -> bool {
        matches!(self, Self::Id)
    }
}

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

pub fn active_lang() -> Lang {
    match ACTIVE_LANG.load(Ordering::Relaxed) {
        1 => Lang::Id,
        _ => Lang::En,
    }
}

pub fn set_active_lang(lang: Lang) {
    ACTIVE_LANG.store(lang as u8, Ordering::Relaxed);
}

#[inline]
pub fn tr(en: &'static str, id: &'static str) -> &'static str {
    if active_lang().is_id() {
        id
    } else {
        en
    }
}

#[inline]
pub fn tr_owned(en: String, id: String) -> String {
    if active_lang().is_id() {
        id
    } else {
        en
    }
}

#[cfg(test)]
mod tests {
    use super::{active_lang, set_active_lang, tr, Lang};

    #[test]
    fn parses_and_switches_languages_with_en_default() {
        assert_eq!(Lang::parse("en"), Ok(Lang::En));
        assert_eq!(Lang::parse("EN-US"), Ok(Lang::En));
        assert_eq!(Lang::parse("id"), Ok(Lang::Id));
        assert_eq!(Lang::parse("id-ID"), Ok(Lang::Id));
        assert!(Lang::parse("fr").is_err());

        set_active_lang(Lang::En);
        assert_eq!(active_lang(), Lang::En);
        assert_eq!(tr("Open AegisPC", "Buka AegisPC"), "Open AegisPC");

        set_active_lang(Lang::Id);
        assert_eq!(active_lang(), Lang::Id);
        assert_eq!(tr("Open AegisPC", "Buka AegisPC"), "Buka AegisPC");

        // Restore default EN
        set_active_lang(Lang::En);
    }
}
