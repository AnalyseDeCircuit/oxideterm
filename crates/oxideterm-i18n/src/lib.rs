include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Locale {
    De,
    En,
    EsEs,
    FrFr,
    It,
    Ja,
    Ko,
    PtBr,
    Vi,
    ZhCn,
    ZhTw,
}

impl Locale {
    fn entries(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::De => DE_ENTRIES,
            Self::En => EN_ENTRIES,
            Self::EsEs => ES_ES_ENTRIES,
            Self::FrFr => FR_FR_ENTRIES,
            Self::It => IT_ENTRIES,
            Self::Ja => JA_ENTRIES,
            Self::Ko => KO_ENTRIES,
            Self::PtBr => PT_BR_ENTRIES,
            Self::Vi => VI_ENTRIES,
            Self::ZhCn => ZH_CN_ENTRIES,
            Self::ZhTw => ZH_TW_ENTRIES,
        }
    }

    fn message(self, key: &str) -> Option<&'static str> {
        let entries = self.entries();
        entries
            .binary_search_by_key(&key, |&(k, _)| k)
            .ok()
            .map(|idx| entries[idx].1)
    }
}

#[derive(Clone, Debug)]
pub struct I18n {
    locale: Locale,
}

impl I18n {
    pub fn new(locale: Locale) -> Self {
        Self { locale }
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }

    pub fn t(&self, key: &str) -> String {
        if self.locale != Locale::En
            && let Some(message) = self.locale.message(key)
        {
            return message.to_owned();
        }
        Locale::En.message(key).unwrap_or(key).to_owned()
    }

    /// Translates a message and substitutes `{name}` placeholders with the
    /// given argument values. Substitution is textual and runs in argument
    /// order, so argument values must not contain the placeholder of a later
    /// argument; callers pass identifiers, numbers and error text, which do
    /// not. Missing arguments keep their placeholder visible instead of
    /// collapsing into an empty span.
    pub fn t_with(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut message = self.t(key);
        for (name, value) in args {
            message = message.replace(&format!("{{{name}}}"), value);
        }
        message
    }
}

impl Default for I18n {
    fn default() -> Self {
        Self::new(Locale::ZhCn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_active_locale() {
        let mut i18n = I18n::default();
        assert_eq!(i18n.t("menu.new_terminal"), "新建终端");
        assert_eq!(i18n.t("missing.key"), "missing.key");

        i18n.set_locale(Locale::En);
        assert_eq!(i18n.t("menu.new_terminal"), "New Terminal");
    }

    #[test]
    fn t_with_substitutes_named_placeholders() {
        let i18n = I18n::default();
        assert_eq!(
            i18n.t_with("terminal.ble.adapter_index_out_of_range", &[("n", "7")]),
            "蓝牙适配器索引 7 越界"
        );
        // A missing argument keeps its placeholder visible so the gap is
        // diagnosable instead of silently producing an empty span.
        assert_eq!(
            i18n.t_with("terminal.ble.adapter_index_out_of_range", &[]),
            "蓝牙适配器索引 {n} 越界"
        );
        // Messages without placeholders ignore the arguments entirely.
        assert_eq!(i18n.t_with("menu.new_terminal", &[("x", "y")]), "新建终端");
    }

    #[test]
    fn split_catalogs_keep_expected_domains() {
        let i18n = I18n::new(Locale::ZhCn);
        assert_eq!(i18n.t("ssh.form.title"), "新建连接");
        assert_eq!(i18n.t("sidebar.panels.sessions"), "活动会话");
        assert_eq!(i18n.t("terminal.local_terminal"), "本地终端");
        assert_eq!(i18n.t("terminal.trzsz.completed_title"), "传输已完成");
    }

    #[test]
    fn locale_catalogs_have_the_same_complete_key_set() {
        use std::collections::BTreeSet;

        let locales = [
            Locale::De,
            Locale::En,
            Locale::EsEs,
            Locale::FrFr,
            Locale::It,
            Locale::Ja,
            Locale::Ko,
            Locale::PtBr,
            Locale::Vi,
            Locale::ZhCn,
            Locale::ZhTw,
        ];
        let keys = |locale: Locale| {
            locale
                .entries()
                .iter()
                .map(|&(key, _)| key)
                .collect::<BTreeSet<_>>()
        };
        let english_keys = keys(Locale::En);

        for locale in locales {
            let localized_keys = keys(locale);
            let missing: Vec<_> = english_keys.difference(&localized_keys).collect();
            let unexpected: Vec<_> = localized_keys.difference(&english_keys).collect();

            assert!(
                missing.is_empty() && unexpected.is_empty(),
                "{locale:?} catalog differs from English; missing: {missing:?}, unexpected: {unexpected:?}"
            );
        }
    }

    #[test]
    fn language_names_are_autonyms_in_every_locale() {
        let expected = [
            ("language.english", "English"),
            ("language.simplified_chinese", "简体中文"),
            ("language.traditional_chinese", "繁體中文"),
            ("language.german", "Deutsch"),
            ("language.spanish", "Español"),
            ("language.french", "Français"),
            ("language.italian", "Italiano"),
            ("language.japanese", "日本語"),
            ("language.korean", "한국어"),
            ("language.portuguese_brazil", "Português (Brasil)"),
            ("language.vietnamese", "Tiếng Việt"),
        ];
        let locales = [
            Locale::De,
            Locale::En,
            Locale::EsEs,
            Locale::FrFr,
            Locale::It,
            Locale::Ja,
            Locale::Ko,
            Locale::PtBr,
            Locale::Vi,
            Locale::ZhCn,
            Locale::ZhTw,
        ];

        for locale in locales {
            let i18n = I18n::new(locale);
            for (key, value) in expected {
                assert_eq!(i18n.t(key), value);
            }
        }
    }
}
