use super::*;
use crate::RegexProfile::{EditorSearch, LoginPrevious, TerminalSearch};

const ADVANCED: UserRegexOptions = UserRegexOptions {
    allow_advanced: true,
    case_insensitive: false,
    multi_line: false,
    whole_word: false,
};

#[test]
fn only_syntax_errors_can_request_advanced_matching() {
    let lookahead = r"foo(?=bar)";
    assert!(matches!(
        UserRegex::compile(lookahead, UserRegexOptions::default(), EditorSearch),
        Err(UserRegexError::InvalidPattern(_))
    ));
    #[cfg(target_family = "wasm")]
    assert!(matches!(
        UserRegex::compile(lookahead, ADVANCED, EditorSearch),
        Err(UserRegexError::UnsupportedFeature(_))
    ));

    // This is valid linear syntax but too large to compile. A retry would
    // instead fail to parse the disabled Unicode flag in fancy-regex.
    assert_eq!(
        UserRegex::compile(r"(?-u:a){1000000}", ADVANCED, LoginPrevious).unwrap_err(),
        UserRegexError::PatternTooLarge
    );
}

#[test]
fn advanced_size_limits_do_not_reject_linear_patterns_or_inputs() {
    let literal = "a".repeat(1_025);
    let text = format!("{}{}", " ".repeat(32_768), literal);
    let re = UserRegex::compile(&literal, ADVANCED, LoginPrevious).unwrap();
    let mut budget = MatchBudget::for_profile(LoginPrevious);
    assert_eq!(re.find_at(&text, 0, &mut budget), Ok(Some(32_768..33_793)));

    let options = UserRegexOptions {
        whole_word: true,
        ..ADVANCED
    };
    // Exactly 1,024 bytes before the whole-word wrapper.
    let pattern = format!("(?=a){}", "a".repeat(1_019));
    assert_eq!(
        UserRegex::compile(&pattern, options, LoginPrevious).unwrap_err(),
        UserRegexError::PatternTooLarge
    );
}

#[test]
fn hit_limit_reports_only_omitted_hits_and_respects_word_boundaries() {
    let options = UserRegexOptions {
        whole_word: true,
        case_insensitive: true,
        ..ADVANCED
    };
    let re = UserRegex::compile("foo|bar", options, LoginPrevious).unwrap();
    let mut budget = MatchBudget::for_profile(LoginPrevious);
    for (text, truncated) in [("xfoo BAR bark", false), ("xfoo BAR foo", true)] {
        let hits = re.find_all(text, false, &mut budget).unwrap();
        assert_eq!(hits.matches, [5..8]);
        assert_eq!(hits.truncated_by_hit_limit, truncated);
    }
}

#[test]
fn editor_expansion_preserves_greedy_names_braces_and_unmatched_groups() {
    let text = "é foo!";
    let replacement = r"pre $0|$1|$1x|${1}x|$word|${word}|$$|$missing|$2|$99|$01|$!|${bad";
    let expected = "pre foo!|foo||foox|foo|foo|$||||foo|$!|${bad";
    for pattern in [
        r"(?P<word>foo)(bar)?!",
        #[cfg(not(target_family = "wasm"))]
        r"(?=foo)(?P<word>foo)(bar)?!",
    ] {
        let re = UserRegex::compile(pattern, ADVANCED, EditorSearch).unwrap();
        let mut budget = MatchBudget::for_profile(EditorSearch);
        let caps = re.captures_at(text, 2, &mut budget).unwrap().unwrap();
        assert_eq!(
            re.capture_names(),
            [(0, None), (1, Some("word".into())), (2, None)]
        );
        assert_eq!(
            re.expand_editor_replacement(text, &caps, replacement),
            expected
        );
    }
}

#[cfg(not(target_family = "wasm"))]
mod native {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn jumpserver_selects_the_non_vnc_name_in_either_menu_order() {
        let re = UserRegex::compile(
            r"(?m)^\t*(?P<id>\d+)\t*\|(?=[^|\r\n]*work)(?![^|\r\n]*vnc)[^|\r\n]*\|",
            ADVANCED,
            LoginPrevious,
        )
        .unwrap();
        let id = re.capture_index("id").unwrap();
        for (first, second, expected) in [
            ("vnc_work", "work-app01", "2"),
            ("work-db02", "work-vnc", "1"),
        ] {
            let menu = format!(
                "ID\t| 名称 | 用户名\n1\t| {first} | work\n2\t| {second} | work\n3\t| admin | work\nID>"
            );
            let mut budget = MatchBudget::for_profile(LoginPrevious);
            let hits = re.captures_all(&menu, true, &mut budget).unwrap();
            assert_eq!(hits.matches[0].get_str(&menu, id), Some(expected));
            assert!(!hits.truncated_by_hit_limit);
        }
    }

    #[test]
    fn log_conditions_must_all_hold_on_the_same_line_in_any_order() {
        let options = UserRegexOptions {
            multi_line: true,
            ..ADVANCED
        };
        let re = UserRegex::compile(
            r"^(?=.*\bERROR\b)(?=.*\buser=alice\b)(?=.*\benv=prod\b).*$",
            options,
            TerminalSearch,
        )
        .unwrap();
        let text = "ERROR user=alice env=prod connection timeout\n\
                    env=prod ERROR user=alice request failed\n\
                    user=alice env=prod ERROR database unavailable\n\
                    ERROR user=bob env=prod connection timeout\n\
                    ERROR user=alice env=test request failed\n\
                    INFO user=alice env=prod";
        let mut budget = MatchBudget::for_profile(TerminalSearch);
        let hits = re.find_all(text, true, &mut budget).unwrap();
        let lines: Vec<_> = hits.matches.into_iter().map(|r| &text[r]).collect();
        assert_eq!(
            lines,
            [
                "ERROR user=alice env=prod connection timeout",
                "env=prod ERROR user=alice request failed",
                "user=alice env=prod ERROR database unavailable",
            ]
        );
    }

    #[test]
    fn backreferences_and_lookbehind_keep_the_original_search_context() {
        for (pattern, text, start, expected) in [
            (r"(\b\w+)\s+\1", "red blue blue", 0, 4..13),
            (r"(?<=id=)\d+", "42 id=123", 6, 6..9),
            (r"(?<!test_)prod", "test_prod prod", 5, 10..14),
        ] {
            let re = UserRegex::compile(pattern, ADVANCED, EditorSearch).unwrap();
            let mut budget = MatchBudget::for_profile(EditorSearch);
            assert_eq!(re.find_at(text, start, &mut budget), Ok(Some(expected)));
        }
    }

    #[test]
    fn lookaround_groups_outside_group_zero_use_absolute_utf8_offsets() {
        let text = "猫 foobar";
        for (pattern, full, group, value) in [
            (r"(?<=(?P<prefix>foo))bar", 7..10, 4..7, "foo"),
            (r"foo(?=(?P<suffix>bar))", 4..7, 7..10, "bar"),
        ] {
            let re = UserRegex::compile(pattern, ADVANCED, EditorSearch).unwrap();
            let mut budget = MatchBudget::for_profile(EditorSearch);
            let caps = re.captures_at(text, 3, &mut budget).unwrap().unwrap();
            assert_eq!(caps.full_match(), Some(full));
            assert_eq!(caps.get(1), Some(group));
            assert_eq!(caps.get_str(text, 1), Some(value));
            assert_eq!(re.expand_editor_replacement(text, &caps, "$1"), value);
        }
    }

    #[test]
    fn empty_assertions_advance_at_utf8_boundaries_even_when_skipped() {
        let text = "foo猫foo";
        for (pattern, expected) in [("(?=foo)", [0..0, 6..6]), ("(?=猫|$)", [3..3, 9..9])] {
            let re = UserRegex::compile(pattern, ADVANCED, TerminalSearch).unwrap();
            let mut budget = MatchBudget::for_profile(TerminalSearch);
            assert_eq!(
                re.find_all(text, false, &mut budget).unwrap().matches,
                expected
            );
            let skipped = re.captures_all(text, true, &mut budget).unwrap();
            assert!(skipped.matches.is_empty());
            assert!(!skipped.truncated_by_hit_limit);
        }
    }

    #[test]
    fn backtracking_exhaustion_is_not_a_miss() {
        let re = UserRegex::compile(r"(?i)(a|b|ab)*(?>c)", ADVANCED, LoginPrevious).unwrap();
        let mut budget = MatchBudget::for_profile(LoginPrevious);
        assert_eq!(re.find_at("abab", 0, &mut budget), Ok(None));
        assert_eq!(
            re.find_at(&"ab".repeat(28), 0, &mut budget),
            Err(UserRegexError::BacktrackLimit)
        );
    }

    #[test]
    fn advanced_search_enforces_capture_input_and_cancellation_limits() {
        let pattern = format!("(?=a){}", "(a)".repeat(33));
        assert_eq!(
            UserRegex::compile(&pattern, ADVANCED, LoginPrevious).unwrap_err(),
            UserRegexError::TooManyCaptures
        );
        let re = UserRegex::compile("(?=é)é", ADVANCED, TerminalSearch).unwrap();
        let flag = Arc::new(AtomicBool::new(false));
        let mut budget = MatchBudget::with_cancel(TerminalSearch, flag.clone());
        let mut text = "é".repeat(8_192);
        assert_eq!(re.is_match(&text, &mut budget), Ok(true));
        text.push('!');
        assert_eq!(
            re.is_match(&text, &mut budget),
            Err(UserRegexError::InputTooLarge)
        );
        flag.store(true, Ordering::Relaxed);
        assert_eq!(
            re.captures_all("é", false, &mut budget),
            Err(UserRegexError::Cancelled)
        );
    }
}
