use std::{fmt::Write as _, io::Read, sync::OnceLock};

use flate2::read::ZlibDecoder;

include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

const ABSENT_ENTRY_LEN: u32 = u32::MAX;
const LOCALE_COUNT: usize = 16;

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
        Self::decode_raw(ZlibDecoder::new(blob))
    }

    fn decode_raw(mut reader: impl Read) -> Self {
        let mut count = [0; 4];
        reader.read_exact(&mut count).expect("i18n entry count");
        let count = u32::from_le_bytes(count) as usize;
        let mut lengths = vec![0; count.checked_mul(4).expect("i18n header length overflow")];
        reader.read_exact(&mut lengths).expect("i18n length header");
        let mut offsets = Vec::with_capacity(count + 1);
        let mut present: Option<Vec<u64>> = None;
        let mut cursor = 0u32;
        offsets.push(0);

        for (index, entry) in lengths.chunks_exact(4).enumerate() {
            let len = u32::from_le_bytes(entry.try_into().unwrap());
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

        // Decode directly into the final string storage, without copying the payload.
        drop(lengths);
        let mut payload_bytes = vec![0; cursor as usize];
        reader.read_exact(&mut payload_bytes).expect("i18n payload");
        assert_eq!(
            reader.read(&mut [0]).expect("i18n stream end"),
            0,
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
        self.find_key(|key| key.cmp(target))
    }

    fn plural_index(&self, base: &str, category: PluralCategory) -> Option<usize> {
        let suffix = category.key_suffix().as_bytes();
        self.find_key(|key| {
            // Compare as bytes: a different key may have a scalar crossing base.len().
            let (prefix, tail) = key.as_bytes().split_at(base.len().min(key.len()));
            prefix.cmp(base.as_bytes()).then_with(|| tail.cmp(suffix))
        })
    }

    fn find_key(&self, compare: impl Fn(&str) -> std::cmp::Ordering) -> Option<usize> {
        let mut low = 0usize;
        let mut high = self.len();
        while low < high {
            let mid = low + (high - low) / 2;
            let current = self.get(mid).unwrap_or("");
            match compare(current) {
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

/// CLDR cardinal plural category for integer counts.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl PluralCategory {
    pub const ALL: [Self; 6] = [
        Self::Zero,
        Self::One,
        Self::Two,
        Self::Few,
        Self::Many,
        Self::Other,
    ];

    pub const fn suffix(self) -> &'static str {
        self.key_suffix().split_at(1).1
    }

    const fn key_suffix(self) -> &'static str {
        match self {
            Self::Zero => "_zero",
            Self::One => "_one",
            Self::Two => "_two",
            Self::Few => "_few",
            Self::Many => "_many",
            Self::Other => "_other",
        }
    }
}

/// CLDR integer cardinal rule for Polish (`pl`):
/// `1 => One`; `2..=4` excluding `12..=14` => `Few`; all other integers => `Many`.
pub const fn cldr_polish_cardinal(count: u64) -> PluralCategory {
    let mod10 = count % 10;
    let mod100 = count % 100;
    if count == 1 {
        PluralCategory::One
    } else if mod10 >= 2 && mod10 <= 4 && !(mod100 >= 12 && mod100 <= 14) {
        PluralCategory::Few
    } else {
        PluralCategory::Many
    }
}

/// CLDR integer cardinal rule for East Slavic languages (`ru`, `uk`, `be`):
/// `mod10 == 1 && mod100 != 11 => One`; `2..=4` excluding `12..=14` => `Few`;
/// all other integers => `Many`.
pub const fn cldr_east_slavic_cardinal(count: u64) -> PluralCategory {
    let mod10 = count % 10;
    let mod100 = count % 100;
    if mod10 == 1 && mod100 != 11 {
        PluralCategory::One
    } else if mod10 >= 2 && mod10 <= 4 && !(mod100 >= 12 && mod100 <= 14) {
        PluralCategory::Few
    } else {
        PluralCategory::Many
    }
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
    Pl,
    PtBr,
    Ru,
    Tr,
    Uk,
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
            Self::Pl => 8,
            Self::PtBr => 9,
            Self::Ru => 10,
            Self::Tr => 11,
            Self::Uk => 12,
            Self::Vi => 13,
            Self::ZhCn => 14,
            Self::ZhTw => 15,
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
            Self::Pl => PL_BLOB,
            Self::PtBr => PT_BR_BLOB,
            Self::Ru => RU_BLOB,
            Self::Tr => TR_BLOB,
            Self::Uk => UK_BLOB,
            Self::Vi => VI_BLOB,
            Self::ZhCn => ZH_CN_BLOB,
            Self::ZhTw => ZH_TW_BLOB,
        }
    }

    fn table(self) -> &'static StringTable {
        LOCALE_TABLES[self.slot()]
            .get_or_init(|| StringTable::decode_compressed(self.compressed_blob()))
    }

    /// Returns the CLDR cardinal plural category for an integer `count`.
    pub const fn plural_category(self, count: u64) -> PluralCategory {
        match self {
            Self::ZhCn | Self::ZhTw | Self::Ja | Self::Ko | Self::Id => PluralCategory::Other,
            // For unscaled integers CLDR's million rule excludes zero.
            Self::FrFr | Self::PtBr | Self::EsEs | Self::It
                if count != 0 && count.is_multiple_of(1_000_000) =>
            {
                PluralCategory::Many
            }
            Self::En | Self::De | Self::EsEs | Self::It | Self::Tr => {
                if count == 1 {
                    PluralCategory::One
                } else {
                    PluralCategory::Other
                }
            }
            Self::FrFr | Self::PtBr | Self::Vi => {
                if count <= 1 {
                    PluralCategory::One
                } else {
                    PluralCategory::Other
                }
            }
            Self::Pl => cldr_polish_cardinal(count),
            Self::Ru | Self::Uk => cldr_east_slavic_cardinal(count),
        }
    }

    /// CLDR integer cardinal categories to cover, including shared translations.
    pub const fn required_plural_categories(self) -> &'static [PluralCategory] {
        match self {
            Self::ZhCn | Self::ZhTw | Self::Ja | Self::Ko | Self::Id => &[PluralCategory::Other],
            Self::En | Self::De | Self::Tr | Self::Vi => {
                &[PluralCategory::One, PluralCategory::Other]
            }
            Self::EsEs | Self::It | Self::FrFr | Self::PtBr => &[
                PluralCategory::One,
                PluralCategory::Many,
                PluralCategory::Other,
            ],
            Self::Pl | Self::Ru | Self::Uk => &[
                PluralCategory::One,
                PluralCategory::Few,
                PluralCategory::Many,
            ],
        }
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
        self.t_ref(key).to_owned()
    }

    /// Borrows the catalog entry or, for an unknown key, the caller's key.
    /// Literal keys therefore yield static text even after a locale change.
    pub fn t_ref<'k>(&self, key: &'k str) -> &'k str {
        let Some(index) = key_table().index_of(key) else {
            return key;
        };
        if let Some(message) = self.locale.table().get(index) {
            return message;
        }
        if self.locale != Locale::En {
            return Locale::En.table().get(index).unwrap_or(key);
        }
        key
    }

    /// Resolves the CLDR plural form for `base_key` and `count` without
    /// substituting placeholders. Lookup order inside a locale is:
    /// `{base_key}_{category}` -> `{base_key}_other` -> `{base_key}`.
    /// When the active locale has none of those forms, falls back to English
    /// using English's own CLDR plural category.
    pub fn t_plural(&self, base_key: &str, count: u64) -> String {
        self.t_plural_ref(base_key, count).to_owned()
    }

    /// Borrowed counterpart of `t_plural`, including locale-specific English fallback.
    pub fn t_plural_ref<'k>(&self, base_key: &'k str, count: u64) -> &'k str {
        if self.locale != Locale::En
            && let Some(message) = lookup_plural_in_locale(self.locale, base_key, count)
        {
            return message;
        }
        lookup_plural_in_locale(Locale::En, base_key, count).unwrap_or(base_key)
    }

    /// Resolves the CLDR plural form for `base_key` and substitutes `{{count}}`
    /// (or `{count}`) with `count`.
    pub fn t_count(&self, base_key: &str, count: u64) -> String {
        self.t_count_with(base_key, count, &[])
    }

    /// Resolves the CLDR plural form for `base_key`, substitutes `{{count}}`
    /// (or `{count}`), and substitutes additional `{{name}}` or `{name}` args.
    pub fn t_count_with(&self, base_key: &str, count: u64, args: &[(&str, &str)]) -> String {
        interpolate(self.t_plural_ref(base_key, count), Some(count), args)
    }

    /// Substitute single- or double-braced names. Missing arguments stay visible;
    /// argument values are literal text, never another template.
    pub fn t_with(&self, key: &str, args: &[(&str, &str)]) -> String {
        interpolate(self.t_ref(key), None, args)
    }

    /// Keep the settings path in both SSH probe views in sync with the connection editor.
    pub fn ssh_login_actions_hint(&self, configured: bool) -> String {
        self.t_with(
            if configured {
                "profiler.probe.check_login_actions"
            } else {
                "profiler.probe.add_login_actions"
            },
            &[
                ("edit", self.t_ref("sessionManager.edit_properties.title")),
                ("actions", self.t_ref("ssh.login_actions.title")),
            ],
        )
    }
}

fn interpolate(template: &str, count: Option<u64>, args: &[(&str, &str)]) -> String {
    if count.is_none() && args.is_empty() {
        return template.to_owned();
    }
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        let width = if rest.starts_with("{{") { 2 } else { 1 };
        let Some(end) = rest[width..].find(['{', '}']).map(|n| n + width) else {
            break;
        };
        let closing = if width == 2 { "}}" } else { "}" };
        if !rest[end..].starts_with(closing) {
            output.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let name = &rest[width..end];
        if name == "count"
            && let Some(count) = count
        {
            write!(output, "{count}").unwrap();
        } else if let Some((_, value)) = args.iter().find(|(key, _)| *key == name) {
            output.push_str(value);
        } else {
            output.push_str(&rest[..end + width]);
        }
        rest = &rest[end + width..];
    }
    output.push_str(rest);
    output
}

fn lookup_plural_in_locale(locale: Locale, base_key: &str, count: u64) -> Option<&'static str> {
    let shared_keys = key_table();
    let table = locale.table();
    let category = locale.plural_category(count);
    if let Some(index) = shared_keys.plural_index(base_key, category)
        && let Some(message) = table.get(index)
    {
        return Some(message);
    }

    if category != PluralCategory::Other
        && let Some(index) = shared_keys.plural_index(base_key, PluralCategory::Other)
        && let Some(message) = table.get(index)
    {
        return Some(message);
    }

    if let Some(index) = shared_keys.index_of(base_key)
        && let Some(message) = table.get(index)
    {
        return Some(message);
    }

    None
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

        let label: &'static str = i18n.t_ref("menu.new_terminal");
        i18n.set_locale(Locale::En);
        assert_eq!(label, "新建终端");
        assert_eq!(i18n.t_ref("menu.new_terminal"), "New Terminal");
        let unknown = String::from("missing.key");
        assert_eq!(i18n.t_ref(&unknown), unknown.as_str());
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
        assert_eq!(
            i18n.t_with(
                "settings_view.discovery.refreshed",
                &[("time", "{count}"), ("count", "7")],
            ),
            "列表已刷新 · {count} · 目标数：7"
        );
        assert_eq!(
            i18n.t_with("sidebar.session_footer_counts", &[("active", "2")]),
            "活动 2 · 已选 {{selected}}"
        );
        assert_eq!(
            interpolate(
                "{count}/{{count}} · {name} {{name}} {missing}",
                Some(3),
                &[("name", "中")]
            ),
            "3/3 · 中 中 {missing}"
        );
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
        use std::collections::{BTreeMap, BTreeSet};

        let locales = [
            Locale::De,
            Locale::En,
            Locale::EsEs,
            Locale::FrFr,
            Locale::Id,
            Locale::It,
            Locale::Ja,
            Locale::Ko,
            Locale::Pl,
            Locale::PtBr,
            Locale::Ru,
            Locale::Tr,
            Locale::Uk,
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

        fn split_plural(key: &str) -> Option<(&str, PluralCategory)> {
            for cat in PluralCategory::ALL {
                let suffix = cat.suffix();
                if let Some(base) = key
                    .strip_suffix(suffix)
                    .and_then(|prefix| prefix.strip_suffix('_'))
                {
                    return Some((base, cat));
                }
            }
            None
        }

        let all_locale_keys: Vec<(Locale, BTreeSet<&str>)> =
            locales.into_iter().map(|l| (l, keys(l))).collect();
        let union: BTreeSet<&str> = all_locale_keys
            .iter()
            .flat_map(|(_, set)| set.iter().copied())
            .collect();

        // A base key forms a plural family when >= 2 distinct forms exist across
        // the catalog union with at least one CLDR plural suffix. Single keys
        // that merely end with `_one` / `_other` (e.g. `error_select_one`) stay plain.
        let mut family_members: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for &key in &union {
            if let Some((base, _)) = split_plural(key) {
                family_members.entry(base).or_default().insert(key);
                if union.contains(base) {
                    family_members.entry(base).or_default().insert(base);
                }
            }
        }
        let plural_families: BTreeSet<&str> = family_members
            .iter()
            .filter(|(_, members)| members.len() >= 2)
            .map(|(&base, _)| base)
            .collect();
        let plural_member_keys: BTreeSet<&str> = family_members
            .iter()
            .filter(|(base, _)| plural_families.contains(*base))
            .flat_map(|(_, members)| members.iter().copied())
            .collect();
        let plain_keys: BTreeSet<&str> = union
            .iter()
            .copied()
            .filter(|key| !plural_member_keys.contains(key))
            .collect();

        for (locale, localized_keys) in &all_locale_keys {
            let missing_plain: Vec<_> = plain_keys
                .iter()
                .filter(|key| !localized_keys.contains(*key))
                .copied()
                .collect();
            let mut missing_plural = Vec::new();
            for &base in &plural_families {
                for &cat in locale.required_plural_categories() {
                    let suffixed = format!("{base}_{}", cat.suffix());
                    // Invariant counted nouns share a base; million forms may
                    // reuse the ordinary plural, never a Slavic singular.
                    let shared = match (*locale, cat) {
                        (_, PluralCategory::Other)
                        | (Locale::Tr | Locale::Vi, PluralCategory::One) => {
                            localized_keys.contains(base)
                        }
                        (
                            Locale::EsEs | Locale::It | Locale::FrFr | Locale::PtBr,
                            PluralCategory::Many,
                        ) => {
                            localized_keys.contains(base)
                                || localized_keys.contains(format!("{base}_other").as_str())
                        }
                        _ => false,
                    };
                    let satisfied = localized_keys.contains(suffixed.as_str()) || shared;
                    if !satisfied {
                        missing_plural.push(suffixed);
                    }
                }
            }
            assert!(
                missing_plain.is_empty() && missing_plural.is_empty(),
                "{locale:?} catalog missing plain keys: {missing_plain:?}, missing plural forms: {missing_plural:?}"
            );
        }
    }

    #[test]
    fn cldr_cardinal_rules_cover_west_european_east_asian_polish_and_east_slavic_boundaries() {
        use PluralCategory::*;

        for locale in [Locale::En, Locale::De, Locale::Tr, Locale::It, Locale::EsEs] {
            assert_eq!(locale.plural_category(0), Other);
            assert_eq!(locale.plural_category(1), One);
            assert_eq!(locale.plural_category(2), Other);
        }

        for locale in [Locale::FrFr, Locale::PtBr, Locale::Vi] {
            assert_eq!(locale.plural_category(0), One);
            assert_eq!(locale.plural_category(1), One);
            assert_eq!(locale.plural_category(2), Other);
        }

        for locale in [Locale::FrFr, Locale::PtBr, Locale::It, Locale::EsEs] {
            assert_eq!(locale.plural_category(1_000_000), Many);
            assert_eq!(locale.plural_category(2_000_000), Many);
            assert_eq!(locale.plural_category(2_000_001), Other);
        }
        assert_eq!(Locale::Vi.plural_category(1_000_000), Other);

        for locale in [
            Locale::ZhCn,
            Locale::ZhTw,
            Locale::Ja,
            Locale::Ko,
            Locale::Id,
        ] {
            assert_eq!(locale.plural_category(0), Other);
            assert_eq!(locale.plural_category(1), Other);
            assert_eq!(locale.plural_category(5), Other);
        }

        // Polish CLDR integer cardinal boundaries (note 21 -> Many, 22..24 -> Few, 12..14 -> Many).
        let polish_cases = [
            (0, Many),
            (1, One),
            (2, Few),
            (3, Few),
            (4, Few),
            (5, Many),
            (11, Many),
            (12, Many),
            (13, Many),
            (14, Many),
            (21, Many),
            (22, Few),
            (24, Few),
            (25, Many),
            (101, Many),
            (112, Many),
            (122, Few),
        ];
        for (n, expected) in polish_cases {
            assert_eq!(Locale::Pl.plural_category(n), expected, "polish n={n}");
        }

        // East Slavic (ru/uk) CLDR integer cardinal boundaries (note 21 -> One, 11 -> Many).
        let east_slavic_cases = [
            (0, Many),
            (1, One),
            (2, Few),
            (4, Few),
            (5, Many),
            (11, Many),
            (12, Many),
            (14, Many),
            (21, One),
            (22, Few),
            (25, Many),
            (101, One),
            (111, Many),
            (112, Many),
            (122, Few),
        ];
        for (n, expected) in east_slavic_cases {
            assert_eq!(Locale::Ru.plural_category(n), expected, "ru n={n}");
            assert_eq!(Locale::Uk.plural_category(n), expected, "uk n={n}");
        }
    }

    #[test]
    fn t_plural_and_t_count_resolve_locale_forms_and_plain_fallback() {
        let en = I18n::new(Locale::En);
        assert_eq!(
            en.t_count("settings_view.sftp.transfer_count", 0),
            "0 transfers"
        );
        assert_eq!(
            en.t_count("settings_view.sftp.transfer_count", 1),
            "1 transfer"
        );
        assert_eq!(
            en.t_count("settings_view.sftp.transfer_count", 4),
            "4 transfers"
        );
        assert_eq!(en.t_plural("sidebar.multiplexer.tabs_suffix", 1), "tab");
        assert_eq!(en.t_plural("sidebar.multiplexer.tabs_suffix", 3), "tabs");
        assert_eq!(en.t_plural_ref("sidebar.multiplexer.tabs_suffix", 1), "tab");
        assert_eq!(en.t_plural_ref("missing.key", 1), "missing.key");

        // French treats 0 as One per CLDR cardinal rules.
        let fr = I18n::new(Locale::FrFr);
        assert_eq!(
            fr.t_count("settings_view.sftp.transfer_count", 0),
            "0 transfert"
        );
        assert_eq!(
            fr.t_count("settings_view.sftp.transfer_count", 1),
            "1 transfert"
        );
        assert_eq!(
            fr.t_count("settings_view.sftp.transfer_count", 2),
            "2 transferts"
        );
        assert_eq!(
            fr.t_count("settings_view.sftp.transfer_count", 1_000_000),
            "1000000 transferts"
        );

        // Polish resolves three cardinal forms (One / Few / Many) directly from catalog.
        let pl = I18n::new(Locale::Pl);
        assert_eq!(
            pl.t_count("settings_view.sftp.transfer_count", 0),
            "0 transferów"
        );
        assert_eq!(
            pl.t_count("settings_view.sftp.transfer_count", 1),
            "1 transfer"
        );
        assert_eq!(
            pl.t_count("settings_view.sftp.transfer_count", 2),
            "2 transfery"
        );
        assert_eq!(
            pl.t_count("settings_view.sftp.transfer_count", 5),
            "5 transferów"
        );
        assert_eq!(
            pl.t_count("settings_view.sftp.transfer_count", 12),
            "12 transferów"
        );
        assert_eq!(
            pl.t_count("settings_view.sftp.transfer_count", 22),
            "22 transfery"
        );

        // Russian and Ukrainian resolve East Slavic cardinal forms (note 21 -> One).
        let ru = I18n::new(Locale::Ru);
        assert_eq!(
            ru.t_count("terminal.session_log.manager_count", 1),
            "1 файл"
        );
        assert_eq!(
            ru.t_count("terminal.session_log.manager_count", 2),
            "2 файла"
        );
        assert_eq!(
            ru.t_count("terminal.session_log.manager_count", 5),
            "5 файлов"
        );
        assert_eq!(
            ru.t_count("terminal.session_log.manager_count", 21),
            "21 файл"
        );

        let uk = I18n::new(Locale::Uk);
        assert_eq!(
            uk.t_count("terminal.session_log.manager_count", 1),
            "1 файл"
        );
        assert_eq!(
            uk.t_count("terminal.session_log.manager_count", 2),
            "2 файли"
        );
        assert_eq!(
            uk.t_count("terminal.session_log.manager_count", 5),
            "5 файлів"
        );
        assert_eq!(
            uk.t_count("terminal.session_log.manager_count", 21),
            "21 файл"
        );

        // Single-key fallback stays compatible without requiring suffix splits.
        let zh = I18n::new(Locale::ZhCn);
        assert_eq!(
            zh.t_count("terminal.session_log.manager_count", 3),
            "3 个文件"
        );
        assert_eq!(
            zh.t_count_with("event_log.audit.page_summary", 2, &[("page", "1")],),
            "第 1 页 · 2 条记录"
        );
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
            ("language.polish", "Polski"),
            ("language.russian", "Русский"),
            ("language.ukrainian", "Українська"),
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
            Locale::Pl,
            Locale::PtBr,
            Locale::Ru,
            Locale::Tr,
            Locale::Uk,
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

        let table = StringTable::decode_raw(raw.as_slice());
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
