use std::{io::Read as _, sync::OnceLock};

use flate2::read::ZlibDecoder;

include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

const ABSENT_ENTRY_LEN: u32 = u32::MAX;
const LOCALE_COUNT: usize = 13;

static KEY_TABLE: OnceLock<StringTable> = OnceLock::new();
static LOCALE_TABLES: [OnceLock<StringTable>; LOCALE_COUNT] =
    [const { OnceLock::new() }; LOCALE_COUNT];

struct StringTable {
    bytes: Box<str>,
    offsets: Box<[u32]>,
    // Allocated only when a catalog has absent entries so complete catalogs
    // avoid extra memory and bitset checks on every lookup.
    present: Option<Box<[u64]>>,
}

impl StringTable {
    fn decode_compressed(blob: &[u8]) -> Self {
        let mut decoder = ZlibDecoder::new(blob);
        let mut raw = Vec::new();
        decoder
            .read_to_end(&mut raw)
            .expect("built-in i18n catalog must be valid zlib data");
        Self::decode_raw(raw)
    }

    fn decode_raw(mut raw: Vec<u8>) -> Self {
        assert!(raw.len() >= 4, "i18n table truncated before entry count");
        let count = u32::from_le_bytes(raw[0..4].try_into().unwrap()) as usize;
        let header_len = 4usize
            .checked_add(count.checked_mul(4).expect("i18n header length overflow"))
            .expect("i18n header length overflow");
        assert!(
            raw.len() >= header_len,
            "i18n table truncated inside length header"
        );

        let mut offsets = Vec::with_capacity(count + 1);
        let mut present: Option<Vec<u64>> = None;
        let mut cursor = 0u32;
        offsets.push(0);

        for index in 0..count {
            let offset = 4 + index * 4;
            let len = u32::from_le_bytes(raw[offset..offset + 4].try_into().unwrap());
            if len == ABSENT_ENTRY_LEN {
                let words = present.get_or_insert_with(|| vec![u64::MAX; count.div_ceil(64)]);
                words[index / 64] &= !(1u64 << (index % 64));
            } else {
                cursor = cursor
                    .checked_add(len)
                    .expect("i18n payload byte offset overflow");
            }
            offsets.push(cursor);
        }

        let payload_bytes = raw.split_off(header_len);
        assert_eq!(
            payload_bytes.len(),
            cursor as usize,
            "i18n payload byte length mismatch"
        );
        let payload =
            String::from_utf8(payload_bytes).expect("i18n payload must contain valid UTF-8");
        for &offset in &offsets {
            assert!(
                payload.is_char_boundary(offset as usize),
                "i18n entry offset is not a UTF-8 char boundary"
            );
        }

        Self {
            bytes: payload.into_boxed_str(),
            offsets: offsets.into_boxed_slice(),
            present: present.map(Vec::into_boxed_slice),
        }
    }

    fn len(&self) -> usize {
        self.offsets.len() - 1
    }

    fn get(&self, index: usize) -> Option<&str> {
        if index >= self.len() {
            return None;
        }
        if let Some(present) = &self.present
            && (present[index / 64] & (1u64 << (index % 64))) == 0
        {
            return None;
        }
        let start = self.offsets[index] as usize;
        let end = self.offsets[index + 1] as usize;
        Some(&self.bytes[start..end])
    }

    fn index_of(&self, target: &str) -> Option<usize> {
        let mut low = 0usize;
        let mut high = self.len();
        while low < high {
            let mid = low + (high - low) / 2;
            let current = self.get(mid).unwrap_or("");
            match current.cmp(target) {
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid,
                std::cmp::Ordering::Equal => return Some(mid),
            }
        }
        None
    }
}

fn key_table() -> &'static StringTable {
    KEY_TABLE.get_or_init(|| StringTable::decode_compressed(KEYS_BLOB))
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Locale {
    De,
    En,
    EsEs,
    FrFr,
    Id,
    It,
    Ja,
    Ko,
    PtBr,
    Tr,
    Vi,
    ZhCn,
    ZhTw,
}

impl Locale {
    fn slot(self) -> usize {
        match self {
            Self::De => 0,
            Self::En => 1,
            Self::EsEs => 2,
            Self::FrFr => 3,
            Self::Id => 4,
            Self::It => 5,
            Self::Ja => 6,
            Self::Ko => 7,
            Self::PtBr => 8,
            Self::Tr => 9,
            Self::Vi => 10,
            Self::ZhCn => 11,
            Self::ZhTw => 12,
        }
    }

    fn compressed_blob(self) -> &'static [u8] {
        match self {
            Self::De => DE_BLOB,
            Self::En => EN_BLOB,
            Self::EsEs => ES_ES_BLOB,
            Self::FrFr => FR_FR_BLOB,
            Self::Id => ID_BLOB,
            Self::It => IT_BLOB,
            Self::Ja => JA_BLOB,
            Self::Ko => KO_BLOB,
            Self::PtBr => PT_BR_BLOB,
            Self::Tr => TR_BLOB,
            Self::Vi => VI_BLOB,
            Self::ZhCn => ZH_CN_BLOB,
            Self::ZhTw => ZH_TW_BLOB,
        }
    }

    fn table(self) -> &'static StringTable {
        LOCALE_TABLES[self.slot()]
            .get_or_init(|| StringTable::decode_compressed(self.compressed_blob()))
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
        let Some(index) = key_table().index_of(key) else {
            return key.to_owned();
        };
        if self.locale != Locale::En
            && let Some(message) = self.locale.table().get(index)
        {
            return message.to_owned();
        }
        Locale::En.table().get(index).unwrap_or(key).to_owned()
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

    /// Keep the settings path in both SSH probe views in sync with the connection editor.
    pub fn ssh_login_actions_hint(&self, configured: bool) -> String {
        self.t(if configured {
            "profiler.probe.check_login_actions"
        } else {
            "profiler.probe.add_login_actions"
        })
        .replace("{{edit}}", &self.t("sessionManager.edit_properties.title"))
        .replace("{{actions}}", &self.t("ssh.login_actions.title"))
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
            Locale::Id,
            Locale::It,
            Locale::Ja,
            Locale::Ko,
            Locale::PtBr,
            Locale::Tr,
            Locale::Vi,
            Locale::ZhCn,
            Locale::ZhTw,
        ];
        let keys = |locale: Locale| {
            let shared_keys = key_table();
            let table = locale.table();
            (0..shared_keys.len())
                .filter_map(|index| table.get(index).map(|_| shared_keys.get(index).unwrap()))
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
            ("language.indonesian", "Bahasa Indonesia"),
            ("language.turkish", "Türkçe"),
        ];
        let locales = [
            Locale::De,
            Locale::En,
            Locale::EsEs,
            Locale::FrFr,
            Locale::Id,
            Locale::It,
            Locale::Ja,
            Locale::Ko,
            Locale::PtBr,
            Locale::Tr,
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

    #[test]
    fn sparse_string_table_distinguishes_absent_empty_and_utf8_entries() {
        // Span past one 64-bit word to exercise multi-word presence bitset indexing.
        let count = 67usize;
        let mut raw = Vec::new();
        raw.extend_from_slice(&(count as u32).to_le_bytes());
        let mut payload = Vec::new();
        for index in 0..count {
            match index {
                0 => {
                    raw.extend_from_slice(&0u32.to_le_bytes());
                }
                1 | 65 => {
                    raw.extend_from_slice(&ABSENT_ENTRY_LEN.to_le_bytes());
                }
                2 => {
                    let s = "Привет";
                    raw.extend_from_slice(&(s.len() as u32).to_le_bytes());
                    payload.extend_from_slice(s.as_bytes());
                }
                66 => {
                    let s = "Łódź";
                    raw.extend_from_slice(&(s.len() as u32).to_le_bytes());
                    payload.extend_from_slice(s.as_bytes());
                }
                _ => {
                    raw.extend_from_slice(&1u32.to_le_bytes());
                    payload.push(b'x');
                }
            }
        }
        raw.extend_from_slice(&payload);

        let table = StringTable::decode_raw(raw);
        assert_eq!(table.len(), count);
        assert_eq!(table.get(0), Some(""));
        assert_eq!(table.get(1), None);
        assert_eq!(table.get(2), Some("Привет"));
        assert_eq!(table.get(64), Some("x"));
        assert_eq!(table.get(65), None);
        assert_eq!(table.get(66), Some("Łódź"));
        assert_eq!(table.get(count), None);
    }
}
