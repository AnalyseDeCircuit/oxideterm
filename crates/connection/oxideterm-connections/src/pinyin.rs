// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use flate2::read::ZlibDecoder;
use std::{io::Read, sync::OnceLock};

pub const PINYIN_FULL_DELIMITER: char = '\x1e';
pub const PINYIN_INITIALS_DELIMITER: char = '\x1f';

const HAN: std::ops::RangeInclusive<char> = '\u{4e00}'..='\u{9fff}';
static TABLE: OnceLock<PinyinTable> = OnceLock::new();

pub fn contains_han(field: &str) -> bool {
    !field.is_ascii() && field.chars().any(|ch| HAN.contains(&ch))
}

struct PinyinTable {
    syllables: Vec<String>,
    indices: Vec<u16>,
}

impl PinyinTable {
    fn load() -> Self {
        let mut bytes = Vec::new();
        ZlibDecoder::new(&include_bytes!("pinyin_table.zlib")[..])
            .read_to_end(&mut bytes)
            .expect("invalid embedded pinyin table");
        let count = u16::from_le_bytes([bytes[0], bytes[1]]);
        let mut data = &bytes[2..];
        // Index zero represents an unmapped scalar.
        let mut syllables = vec![String::new()];
        for _ in 0..count {
            let len = data[0] as usize;
            let (word, rest) = data[1..].split_at(len);
            syllables.push(
                std::str::from_utf8(word)
                    .expect("invalid syllable")
                    .to_owned(),
            );
            data = rest;
        }
        assert_eq!(data.len(), 2 * (0x9fff - 0x4e00 + 1));
        let indices = data
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        Self { syllables, indices }
    }

    fn reading(&self, han: char) -> &str {
        let index = self.indices[han as usize - *HAN.start() as usize];
        &self.syllables[index as usize]
    }
}

// Longest first: a phrase consumes all its characters before alternate readings apply.
const PHRASES: &[(&str, &[&str])] = &[
    ("长连接", &["chang", "lian", "jie"]),
    ("重庆", &["chong", "qing"]),
    ("长春", &["chang", "chun"]),
    ("长沙", &["chang", "sha"]),
    ("长治", &["chang", "zhi"]),
    ("厦门", &["xia", "men"]),
    ("成都", &["cheng", "du"]),
    ("首都", &["shou", "du"]),
    ("都会", &["du", "hui"]),
    ("都市", &["du", "shi"]),
    ("沈阳", &["shen", "yang"]),
    ("乐山", &["le", "shan"]),
    ("乐清", &["yue", "qing"]),
    ("乐亭", &["lao", "ting"]),
    ("蚌埠", &["beng", "bu"]),
    ("东莞", &["dong", "guan"]),
    ("六安", &["lu", "an"]),
    ("朝阳", &["chao", "yang"]),
    ("单县", &["shan", "xian"]),
    ("宿迁", &["su", "qian"]),
    ("蔚县", &["yu", "xian"]),
    ("解州", &["xie", "zhou"]),
    ("繁峙", &["fan", "shi"]),
    ("秘鲁", &["bi", "lu"]),
    ("济宁", &["ji", "ning"]),
    ("济南", &["ji", "nan"]),
    ("番禺", &["pan", "yu"]),
    ("台州", &["tai", "zhou"]),
    ("丽水", &["li", "shui"]),
    ("衢州", &["qu", "zhou"]),
    ("亳州", &["bo", "zhou"]),
    ("涪陵", &["fu", "ling"]),
    ("银行", &["yin", "hang"]),
    ("行业", &["hang", "ye"]),
    ("排行", &["pai", "hang"]),
    ("重连", &["chong", "lian"]),
    ("重启", &["chong", "qi"]),
    ("重载", &["chong", "zai"]),
    ("重试", &["chong", "shi"]),
    ("重置", &["chong", "zhi"]),
    ("重复", &["chong", "fu"]),
    ("密钥", &["mi", "yao"]),
    ("秘钥", &["mi", "yao"]),
    ("缓存", &["huan", "cun"]),
    ("校验", &["jiao", "yan"]),
    ("调度", &["diao", "du"]),
    ("会计", &["kuai", "ji"]),
    ("音乐", &["yin", "yue"]),
];

fn alternatives(ch: char) -> Option<[&'static str; 2]> {
    Some(match ch {
        '重' => ["zhong", "chong"],
        '长' => ["chang", "zhang"],
        '行' => ["xing", "hang"],
        '都' => ["dou", "du"],
        '厦' => ["xia", "sha"],
        '乐' => ["le", "yue"],
        '调' => ["diao", "tiao"],
        '藏' => ["cang", "zang"],
        '朝' => ["chao", "zhao"],
        _ => return None,
    })
}

#[derive(Clone, Default)]
struct Alias {
    full: String,
    initials: String,
    numbered: String,
}

impl Alias {
    fn push_syllable(&mut self, syllable: &str) {
        self.full.push_str(syllable);
        let initial = syllable.as_bytes()[0] as char;
        self.initials.push(initial);
        self.numbered.push(initial);
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PinyinSearchIndex {
    pub full: Vec<String>,
    pub initials: Vec<String>,
}

impl PinyinSearchIndex {
    pub fn from_fields<'a>(fields: impl IntoIterator<Item = &'a str>) -> Self {
        let mut index = Self::default();
        for field in fields {
            if contains_han(field) {
                index.add_field(field, TABLE.get_or_init(PinyinTable::load));
            }
        }
        index
    }

    fn add_field(&mut self, mut field: &str, table: &PinyinTable) {
        let mut aliases = vec![Alias::default()];
        let mut choice_bits = [1_usize, 2].into_iter().cycle();
        while let Some(ch) = field.chars().next() {
            if HAN.contains(&ch) {
                if let Some((phrase, words)) = PHRASES.iter().find(|(p, _)| field.starts_with(*p)) {
                    for alias in &mut aliases {
                        for word in *words {
                            alias.push_syllable(word);
                        }
                    }
                    field = &field[phrase.len()..];
                    continue;
                }
                if let Some(readings) = alternatives(ch) {
                    // Reuse two choice bits for later ambiguities instead of growing a product.
                    if aliases.len() < 4 {
                        aliases.extend_from_within(..);
                    }
                    let bit = choice_bits.next().unwrap();
                    for (i, alias) in aliases.iter_mut().enumerate() {
                        alias.push_syllable(readings[usize::from(i & bit != 0)]);
                    }
                } else {
                    let word = table.reading(ch);
                    if !word.is_empty() {
                        for alias in &mut aliases {
                            alias.push_syllable(word);
                        }
                    }
                }
            } else {
                for alias in &mut aliases {
                    alias.full.extend(ch.to_lowercase());
                    alias.initials.extend(ch.to_lowercase());
                    if ch.is_ascii_digit() {
                        alias.numbered.push(ch);
                    }
                }
            }
            field = &field[ch.len_utf8()..];
        }
        for alias in aliases {
            add_forms(&mut self.full, alias.full);
            add_forms(&mut self.initials, alias.initials);
            // A numbered host can be looked up without its Latin service name (gz01).
            if alias.numbered.contains(|c: char| c.is_ascii_digit()) {
                add_unique(&mut self.initials, alias.numbered);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.full.is_empty() && self.initials.is_empty()
    }

    pub fn matches_full(&self, normalized_query: &str) -> bool {
        self.full.iter().any(|s| s.contains(normalized_query))
    }

    pub fn matches_initials(&self, normalized_query: &str) -> bool {
        self.initials.iter().any(|s| s.contains(normalized_query))
    }

    pub fn matches_query(&self, normalized_query: &str) -> bool {
        self.matches_full(normalized_query) || self.matches_initials(normalized_query)
    }
}

fn add_forms(forms: &mut Vec<String>, value: String) {
    let compact = (!value.chars().all(char::is_alphanumeric))
        .then(|| value.chars().filter(|ch| ch.is_alphanumeric()).collect());
    add_unique(forms, value);
    if let Some(compact) = compact {
        add_unique(forms, compact);
    }
}

fn add_unique(forms: &mut Vec<String>, value: String) {
    if !value.is_empty() && !forms.contains(&value) {
        forms.push(value);
    }
}

pub fn append_pinyin_search_channels<'a>(
    haystack: &mut String,
    fields: impl IntoIterator<Item = &'a str>,
) {
    let index = PinyinSearchIndex::from_fields(fields);
    if !index.is_empty() {
        haystack.push(PINYIN_FULL_DELIMITER);
        haystack.push_str(&index.full.join("\n"));
        haystack.push(PINYIN_INITIALS_DELIMITER);
        haystack.push_str(&index.initials.join("\n"));
    }
}

pub fn matches_search_fields<'a>(fields: impl IntoIterator<Item = &'a str>, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || fields.into_iter().any(|field| {
            field.to_lowercase().contains(&query)
                || PinyinSearchIndex::from_fields([field]).matches_query(&query)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_preserve_service_names_and_resolve_phrases() {
        for (name, full, initials) in [
            ("北京生产服务器", "beijingshengchanfuwuqi", "bjscfwq"),
            ("北京测试服务器", "beijingceshifuwuqi", "bjcsfwq"),
            ("上海数据库", "shanghaishujuku", "shsjk"),
            ("重庆电信-香港BGP", "chongqingdianxin", "cqdx"),
            ("厦门", "xiamen", "xm"),
            ("成都", "chengdu", "cd"),
            ("长春", "changchun", "cc"),
            ("银行重连", "yinhangchonglian", "yhcl"),
        ] {
            let index = PinyinSearchIndex::from_fields([name]);
            assert!(index.matches_full(full), "{name}");
            assert!(index.matches_initials(initials), "{name}");
        }
        let index = PinyinSearchIndex::from_fields(["广州-Redis-01"]);
        assert_eq!(index.full, ["guangzhou-redis-01", "guangzhouredis01"]);
        assert_eq!(index.initials, ["gz-redis-01", "gzredis01", "gz01"]);
        assert!(!index.matches_query("gz02"));
    }

    #[test]
    fn group_and_tag_aliases_are_unique_and_separate_from_raw_text() {
        assert_eq!(
            PinyinSearchIndex::from_fields(["db-01", "prod"]),
            PinyinSearchIndex::default()
        );
        let fields = ["db-01", "上海", "生产", "生产"];
        let mut text = String::from("db-01");
        append_pinyin_search_channels(&mut text, fields);
        assert_eq!(text, "db-01\x1eshanghai\nshengchan\x1fsh\nsc");
        assert!(matches_search_fields(fields, " SHANGHAI "));
        assert!(matches_search_fields(fields, "SC"));
        assert!(!matches_search_fields(fields, "shsc"));
    }

    #[test]
    fn alternate_readings_are_bounded_and_never_override_a_phrase() {
        let index = PinyinSearchIndex::from_fields(["重庆行长"]);
        assert!(index.matches_full("chongqinghangzhang"));
        assert!(index.matches_full("chongqingxingchang"));
        assert!(!index.matches_full("zhongqing"));
        let index = PinyinSearchIndex::from_fields(["重长行都厦乐调藏朝".repeat(32).as_str()]);
        assert_eq!(index.full.len(), 4);
        assert!(index.matches_full("chongzhanghangdushayuetiaozangzhao"));
    }
}
