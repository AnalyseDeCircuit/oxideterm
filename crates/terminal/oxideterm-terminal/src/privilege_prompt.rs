use zeroize::Zeroizing;

const MAX_PROMPT_LINE_BYTES: usize = 2_048;
const RETAINED_PROMPT_LINE_BYTES: usize = 1_024;

/// A password prompt classified directly from decoded terminal output.
#[derive(Clone, Eq, PartialEq)]
pub enum TerminalPrivilegePrompt {
    Sudo {
        username: Option<String>,
        prompt_text: String,
    },
    Su {
        target_user: Option<String>,
        prompt_text: String,
    },
    GenericPassword {
        prompt_text: String,
    },
}

impl std::fmt::Debug for TerminalPrivilegePrompt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sudo { username, .. } => formatter
                .debug_struct("Sudo")
                .field("has_username", &username.is_some())
                .field("prompt_text", &"<redacted>")
                .finish(),
            Self::Su { target_user, .. } => formatter
                .debug_struct("Su")
                .field("has_target_user", &target_user.is_some())
                .field("prompt_text", &"<redacted>")
                .finish(),
            Self::GenericPassword { .. } => formatter
                .debug_struct("GenericPassword")
                .field("prompt_text", &"<redacted>")
                .finish(),
        }
    }
}

/// A semantic prompt transition emitted by a terminal session.
#[derive(Clone, Eq, PartialEq)]
pub enum TerminalPrivilegePromptEvent {
    Visible {
        prompt: TerminalPrivilegePrompt,
        retry: bool,
    },
    Dismissed,
}

impl std::fmt::Debug for TerminalPrivilegePromptEvent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Visible { prompt, retry } => formatter
                .debug_struct("Visible")
                .field("prompt", prompt)
                .field("retry", retry)
                .finish(),
            Self::Dismissed => formatter.write_str("Dismissed"),
        }
    }
}

/// Incrementally recognizes password prompts without copying the full output
/// stream into the UI event queue.
pub(crate) struct TerminalPrivilegePromptStream {
    current_line: Zeroizing<String>,
    pending_carriage_return: bool,
    retry_pending: bool,
    prompt_visible: bool,
    emitted_line: Option<String>,
}

impl Default for TerminalPrivilegePromptStream {
    fn default() -> Self {
        Self {
            current_line: Zeroizing::new(String::new()),
            pending_carriage_return: false,
            retry_pending: false,
            prompt_visible: false,
            emitted_line: None,
        }
    }
}

impl TerminalPrivilegePromptStream {
    pub(crate) fn idle(&self) -> bool {
        !self.prompt_visible
            && self.current_line.is_empty()
            && !self.pending_carriage_return
            && self.emitted_line.is_none()
            && !self.retry_pending
    }

    /// Controls and text have already been separated. Only prompt delimiters
    /// need inspection, and a completed ordinary line needs no retained copy.
    pub(crate) fn push_printable(
        &mut self,
        mut text: &str,
        ascii: bool,
        events: &mut Vec<TerminalPrivilegePromptEvent>,
    ) {
        if self.pending_carriage_return && !text.is_empty() {
            self.current_line.clear();
            self.emitted_line = None;
            self.pending_carriage_return = false;
        }
        while !text.is_empty() {
            let Some(end) = prompt_colon(text, ascii, false) else {
                if ascii {
                    self.append_printable_ascii(text);
                } else {
                    self.append_printable_text(text);
                }
                break;
            };
            let through = end
                + if text.as_bytes()[end] == b':' {
                    1
                } else {
                    '：'.len_utf8()
                };
            self.append_printable_text(&text[..through]);
            self.detect_current_prompt(events);
            text = &text[through..];
        }
    }

    pub(crate) fn push_lines(
        &mut self,
        text: &str,
        ends: &[usize],
        ascii: bool,
        events: &mut Vec<TerminalPrivilegePromptEvent>,
    ) {
        if !self.prompt_visible && prompt_colon(text, ascii, false).is_none() {
            self.current_line.clear();
            self.pending_carriage_return = false;
            self.emitted_line = None;
            return;
        }
        let mut start = 0;
        for &end in ends {
            self.push_line(&text[start..end - 2], ascii, events);
            start = end;
        }
    }

    fn push_line(
        &mut self,
        line: &str,
        ascii: bool,
        events: &mut Vec<TerminalPrivilegePromptEvent>,
    ) {
        // A complete, independent record can be rejected while borrowed.
        // Never discard partial prefixes, retries or dismissal transitions.
        if !self.prompt_visible
            && prompt_colon(line, ascii, true).is_none_or(|last| {
                self.current_line.is_empty()
                    && !contains_password_prompt_candidate(&line[..last], ascii)
            })
        {
            self.current_line.clear();
            self.pending_carriage_return = false;
            self.emitted_line = None;
            return;
        }
        self.push_printable(line, ascii, events);
        self.push_control(b'\n', events);
    }

    pub(crate) fn push_styled_line(
        &mut self,
        spans: &[(&str, oxideterm_terminal_engine::screen::cell::Cell)],
        events: &mut Vec<TerminalPrivilegePromptEvent>,
    ) {
        if let [(text, _)] = spans {
            self.push_line(text, true, events);
            return;
        }
        if !self.prompt_visible {
            // SGR records contain only ASCII. Locate the last possible prompt
            // once and check labels across style boundaries without joining spans.
            let Some((end, colon)) =
                spans.iter().enumerate().rev().find_map(|(i, (s, _))| {
                    memchr::memrchr(b':', s.as_bytes()).map(|col| (i, col))
                })
            else {
                self.current_line.clear();
                self.pending_carriage_return = false;
                self.emitted_line = None;
                return;
            };
            if self.idle() && !styled_candidate(&spans[..=end], colon) {
                return;
            }
        }
        // Labels can straddle SGR boundaries. Even a rejected record can
        // dismiss a previous prompt, so replay active transitions in order.
        for (text, _) in spans {
            self.push_printable(text, true, events);
        }
        self.push_control(b'\n', events);
    }

    pub(crate) fn push_control(
        &mut self,
        byte: u8,
        events: &mut Vec<TerminalPrivilegePromptEvent>,
    ) {
        self.apply_character(char::from(byte), events);
    }

    fn append_printable_text(&mut self, mut text: &str) {
        while !text.is_empty() {
            let limit = (MAX_PROMPT_LINE_BYTES + 1 - self.current_line.len()).min(text.len());
            let end = text.ceil_char_boundary(limit);
            self.current_line.push_str(&text[..end]);
            self.bound_current_line();
            text = &text[end..];
        }
    }

    fn append_printable_ascii(&mut self, mut text: &str) {
        let first = MAX_PROMPT_LINE_BYTES + 1 - self.current_line.len();
        if text.len() < first {
            self.current_line.push_str(text);
            return;
        }
        self.current_line.push_str(&text[..first]);
        self.bound_current_line();
        text = &text[first..];

        // After one more trim, the entire retained window is ASCII from this span.
        // Skip complete watermark cycles, keeping the same tail as scalar appends.
        let next = MAX_PROMPT_LINE_BYTES + 1 - self.current_line.len();
        if text.len() >= next {
            let cycle = MAX_PROMPT_LINE_BYTES + 1 - RETAINED_PROMPT_LINE_BYTES;
            let last_trim = next + (text.len() - next) / cycle * cycle;
            self.current_line.clear();
            text = &text[last_trim - RETAINED_PROMPT_LINE_BYTES..];
        }
        self.current_line.push_str(text);
    }

    fn apply_character(&mut self, character: char, events: &mut Vec<TerminalPrivilegePromptEvent>) {
        if character == '\r' {
            self.pending_carriage_return = true;
            return;
        }
        if character == '\n' {
            self.finish_line(events);
            self.pending_carriage_return = false;
            return;
        }
        if self.pending_carriage_return {
            // A bare carriage return means subsequent output overwrites the
            // current terminal line rather than extending it.
            self.current_line.clear();
            self.emitted_line = None;
            self.pending_carriage_return = false;
        }
        if character == '\u{8}' {
            self.current_line.pop();
            self.emitted_line = None;
            return;
        }
        if character.is_control() {
            return;
        }

        self.current_line.push(character);
        self.bound_current_line();
        if matches!(character, ':' | '：') {
            self.detect_current_prompt(events);
        }
    }

    fn finish_line(&mut self, events: &mut Vec<TerminalPrivilegePromptEvent>) {
        let normalized_line = self.current_line.trim();
        if !self.prompt_visible {
            self.current_line.clear();
            self.emitted_line = None;
            return;
        }

        let line_has_prompt = detect_terminal_privilege_prompt(normalized_line).is_some();
        if looks_like_retry_notice(normalized_line) {
            self.retry_pending = true;
        } else if !line_has_prompt && !normalized_line.is_empty() {
            self.prompt_visible = false;
            self.retry_pending = false;
            events.push(TerminalPrivilegePromptEvent::Dismissed);
        }
        self.current_line.clear();
        self.emitted_line = None;
    }

    fn detect_current_prompt(&mut self, events: &mut Vec<TerminalPrivilegePromptEvent>) {
        let normalized_line = self.current_line.trim();
        if self.emitted_line.as_deref() == Some(normalized_line) {
            return;
        }
        let Some(prompt) = detect_terminal_privilege_prompt(normalized_line) else {
            return;
        };
        self.emitted_line = Some(normalized_line.to_string());
        self.prompt_visible = true;
        events.push(TerminalPrivilegePromptEvent::Visible {
            prompt,
            retry: std::mem::take(&mut self.retry_pending),
        });
    }

    fn bound_current_line(&mut self) {
        if self.current_line.len() <= MAX_PROMPT_LINE_BYTES {
            return;
        }
        // Trim to a lower watermark so a long terminal line does not shift the
        // retained prompt tail after every additional character.
        let mut start = self.current_line.len() - RETAINED_PROMPT_LINE_BYTES;
        while !self.current_line.is_char_boundary(start) {
            start += 1;
        }
        self.current_line.drain(..start);
        self.emitted_line = None;
    }
}

pub(crate) struct PromptBatch<'a>(
    pub(crate) &'a mut TerminalPrivilegePromptStream,
    pub(crate) &'a mut Vec<TerminalPrivilegePromptEvent>,
);

impl oxideterm_terminal_engine::stream::TextObserver for PromptBatch<'_> {
    fn text(&mut self, text: &str, ascii: bool) {
        if text != "\x7f" {
            self.0.push_printable(text, ascii, self.1);
        }
    }

    fn control(&mut self, byte: u8) {
        self.0.push_control(byte, self.1);
    }

    fn lines(&mut self, text: &str, ends: &[usize], ascii: bool) {
        self.0.push_lines(text, ends, ascii, self.1);
    }
}

/// Classifies a normalized terminal line as a standard password prompt.
pub fn detect_terminal_privilege_prompt(line: &str) -> Option<TerminalPrivilegePrompt> {
    let line = line.trim();
    if line.is_empty()
        || strip_prompt_colon(line).is_none()
        || !contains_password_prompt_candidate(line, false)
    {
        return None;
    }

    let prompt = if let Some(username) = parse_sudo_prompt(line) {
        TerminalPrivilegePrompt::Sudo {
            username,
            prompt_text: line.to_string(),
        }
    } else if let Some(target_user) = parse_su_prompt(line) {
        TerminalPrivilegePrompt::Su {
            target_user,
            prompt_text: line.to_string(),
        }
    } else if is_generic_password_prompt(line) {
        TerminalPrivilegePrompt::GenericPassword {
            prompt_text: line.to_string(),
        }
    } else {
        return None;
    };

    (!looks_like_password_result(line)).then_some(prompt)
}

// EF may start many different UTF-8 scalars; only EF BC 9A is a fullwidth colon.
fn prompt_colon(text: &str, ascii: bool, last: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    if ascii {
        return if last {
            memchr::memrchr(b':', bytes)
        } else {
            memchr::memchr(b':', bytes)
        };
    }
    let mut candidates = memchr::memchr2_iter(b':', 0xef, bytes);
    let is_colon = |&i: &usize| bytes[i] == b':' || bytes[i..].starts_with("：".as_bytes());
    if last {
        candidates.rfind(is_colon)
    } else {
        candidates.find(is_colon)
    }
}

fn styled_candidate(
    spans: &[(&str, oxideterm_terminal_engine::screen::cell::Cell)],
    colon: usize,
) -> bool {
    let end = spans.len() - 1;
    for (i, (s, _)) in spans.iter().enumerate() {
        let text = if i == end { &s[..colon] } else { *s };
        if contains_password_prompt_candidate(text, true) {
            return true;
        }
        if i == end {
            break;
        }
        // A label split across color changes must start in the last
        // (longest label - 1) bytes of this span. No scratch string is needed.
        for &(label, _) in ASCII_LABELS {
            let n = text.len().min(label.len() - 1);
            for cut in 1..=n {
                if text.as_bytes()[text.len() - cut..].eq_ignore_ascii_case(&label[..cut])
                    && spans[i + 1..=end]
                        .iter()
                        .flat_map(|(s, _)| s.bytes())
                        .take(label.len() - cut)
                        .map(|b| b.to_ascii_lowercase())
                        .eq(label[cut..].iter().copied())
                {
                    return true;
                }
            }
        }
    }
    false
}

// Each offset identifies the first ASCII 'a' in a candidate label.
const ASCII_LABELS: &[(&[u8], usize)] = &[
    (b"password", 1),
    (b"passwort", 1),
    (b"contra", 5),
    (b"senha", 4),
    (b"mot de passe", 8),
];

fn contains_password_prompt_candidate(line: &str, ascii: bool) -> bool {
    let bytes = line.as_bytes();
    // All Latin labels contain an A. Probe only those positions rather than
    // folding every byte of timestamps, JSON keys and console output.
    if bytes.len() >= 5
        && memchr::memchr2_iter(b'a', b'A', bytes).any(|i| {
            if i == 0 {
                return false;
            }
            let before = bytes[i - 1].to_ascii_lowercase();
            ASCII_LABELS.iter().any(|&(label, anchor)| {
                i >= anchor
                    && before == label[anchor - 1]
                    && starts_with_ascii_case_insensitive(&bytes[i - anchor..], label)
            })
        })
    {
        return true;
    }
    if ascii {
        return false;
    }
    // Chinese labels also allow intervening whitespace.
    memchr::memchr2_iter(0xe5, 0xe3, bytes).any(|i| {
        let rest = &bytes[i..];
        rest.starts_with("密".as_bytes())
            || rest.starts_with("口".as_bytes())
            || rest.starts_with("パスワード".as_bytes())
    }) || memchr::memchr2_iter(0xd0, 0xec, bytes).any(|i| {
        bytes[i..].starts_with("пароль".as_bytes()) || bytes[i..].starts_with("암호".as_bytes())
    })
}

fn starts_with_ascii_case_insensitive(text: &[u8], prefix: &[u8]) -> bool {
    text.get(..prefix.len())
        .is_some_and(|candidate| candidate.eq_ignore_ascii_case(prefix))
}

fn parse_sudo_prompt(line: &str) -> Option<Option<String>> {
    if strip_sudo_marker(line).is_none()
        && let Some(username) = parse_sudo_username_body(line)
    {
        return Some(username);
    }

    let body = strip_sudo_marker(line)?;
    let prompt_body = strip_prompt_colon(body)?;
    if prompt_body.is_empty() || !is_password_prompt_text(line) {
        return None;
    }
    parse_sudo_username_body(body).or_else(|| is_password_label(prompt_body).then_some(None))
}

fn strip_sudo_marker(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if !trimmed
        .get(.."[sudo".len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("[sudo"))
    {
        return None;
    }
    let marker_end = trimmed.find(']')?;
    Some(trimmed[marker_end + 1..].trim())
}

fn parse_sudo_username_body(line: &str) -> Option<Option<String>> {
    let prompt = strip_prompt_colon(line)?;
    let prefixes = [
        "password for ",
        "passwort für ",
        "passwort fuer ",
        "contraseña para ",
        "contrasena para ",
        "senha para ",
        "mot de passe de ",
        "mot de passe pour ",
        "password di ",
        "пароль для ",
    ];
    for prefix in prefixes {
        if let Some(username) = strip_prefix_ascii_case_insensitive(prompt, prefix) {
            return Some(non_empty_username(username));
        }
    }

    for suffix in ["のパスワード", "암호"] {
        if let Some(username) = prompt.strip_suffix(suffix) {
            return Some(non_empty_username(username));
        }
    }
    parse_cjk_possessive_password_body(prompt)
}

fn parse_su_prompt(line: &str) -> Option<Option<String>> {
    let prompt = strip_prompt_colon(line)?;
    let prefix = prompt.get(..3)?;
    if !prefix.eq_ignore_ascii_case("su:") {
        return None;
    }
    is_password_label(prompt[3..].trim()).then_some(None)
}

fn strip_prompt_colon(line: &str) -> Option<&str> {
    line.trim()
        .strip_suffix(':')
        .or_else(|| line.trim().strip_suffix('：'))
        .map(str::trim)
}

fn strip_prefix_ascii_case_insensitive<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let candidate = text.get(..prefix.len())?;
    candidate
        .eq_ignore_ascii_case(prefix)
        .then(|| text[prefix.len()..].trim())
}

fn non_empty_username(username: &str) -> Option<String> {
    let username = username.trim();
    (!username.is_empty()).then(|| username.to_string())
}

fn is_generic_password_prompt(line: &str) -> bool {
    strip_prompt_colon(line).is_some_and(is_password_label)
}

fn is_password_prompt_text(line: &str) -> bool {
    let Some(prompt) = strip_prompt_colon(line) else {
        return false;
    };
    let lower = prompt.to_ascii_lowercase();
    lower.contains("password")
        || lower.contains("passwort")
        || lower.contains("contraseña")
        || lower.contains("contrasena")
        || lower.contains("senha")
        || lower.contains("mot de passe")
        || lower.contains("пароль")
        || contains_cjk_password_label(prompt)
        || prompt.contains("パスワード")
        || prompt.contains("암호")
}

fn is_password_label(label: &str) -> bool {
    let label = label.trim();
    [
        "password",
        "passwort",
        "contraseña",
        "contrasena",
        "senha",
        "mot de passe",
    ]
    .iter()
    .any(|candidate| label.eq_ignore_ascii_case(candidate))
        || is_cjk_password_label(label)
        || matches!(label, "パスワード" | "암호" | "пароль")
}

fn parse_cjk_possessive_password_body(line: &str) -> Option<Option<String>> {
    let marker = line.find('的')?;
    let username = line[..marker].trim();
    let label = line[marker + '的'.len_utf8()..].trim();
    is_cjk_password_label(label).then(|| non_empty_username(username))
}

fn contains_cjk_password_label(text: &str) -> bool {
    let compact = cjk_label_compact(text);
    compact.contains("密码") || compact.contains("密碼") || compact.contains("口令")
}

fn is_cjk_password_label(label: &str) -> bool {
    matches!(cjk_label_compact(label).as_str(), "密码" | "密碼" | "口令")
}

fn cjk_label_compact(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

fn looks_like_password_result(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let has_password = lower.contains("password") || line.contains('密') && line.contains('码');
    let has_result = [
        "accepted",
        "changed",
        "updated",
        "success",
        "failed",
        "incorrect",
        "denied",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    has_password && has_result
}

fn looks_like_retry_notice(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    [
        "sorry",
        "try again",
        "incorrect",
        "authentication failure",
        "permission denied",
        "对不起",
        "重试",
        "再试",
        "错误",
        "失敗",
        "失败",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Feed {
        text: oxideterm_terminal_engine::stream::TextStream,
        prompts: TerminalPrivilegePromptStream,
    }

    impl Feed {
        fn observe(&mut self, bytes: &[u8]) -> Vec<TerminalPrivilegePromptEvent> {
            let mut events = Vec::new();
            self.text
                .advance(bytes, &mut PromptBatch(&mut self.prompts, &mut events));
            events
        }
    }

    #[test]
    fn chunked_prompt_observation_agrees_with_scalar_dispatch_at_trims_and_invalid_utf8() {
        let padding = "界".repeat(350) + &" ".repeat(MAX_PROMPT_LINE_BYTES * 4);
        let mut bytes = padding.into_bytes();
        bytes.extend_from_slice(b"[sudo] password for deploy:\r\nSorry, try again.\n");
        bytes.extend_from_slice("密码：\x1b[0m\r\n".as_bytes());
        bytes.extend_from_slice(b"finished\xff\n");
        for width in [7, 1027, 8192, bytes.len()] {
            let mut batch = Feed::default();
            let mut scalar = TerminalPrivilegePromptStream::default();
            // Only complete scalars are visible at a read boundary. The fixture
            // has one known SGR and one invalid byte; neither is a text prefix.
            let mut processed = 0;
            let mut offset = 0;
            let mut sgr = false;
            for chunk in bytes.chunks(width) {
                let mut expected = Vec::new();
                offset += chunk.len();
                let tail = &bytes[processed..offset];
                let ready = tail
                    .utf8_chunks()
                    .map(|part| {
                        let invalid = part.invalid();
                        part.valid().len()
                            + if std::str::from_utf8(invalid)
                                .is_err_and(|e| e.error_len().is_some())
                            {
                                invalid.len()
                            } else {
                                0
                            }
                    })
                    .sum::<usize>();
                for c in String::from_utf8_lossy(&tail[..ready]).chars() {
                    if c == '\x1b' {
                        sgr = true;
                    } else if sgr {
                        sgr = c != 'm';
                    } else {
                        scalar.apply_character(c, &mut expected);
                    }
                }
                processed += ready;
                assert_eq!(batch.observe(chunk), expected);
                assert!(batch.prompts.current_line.as_str() == scalar.current_line.as_str());
            }
        }
    }

    #[test]
    fn batched_text_preserves_prompt_transitions_across_chunks() {
        let output = format!(
            "{}\r\x1b]0;Password:\x07\x1b[31mPassworz\x08d:\x1b[0m\nSorry, try again.\nPassword:\nfinished\n",
            "x".repeat(MAX_PROMPT_LINE_BYTES * 3)
        );
        let visible = |retry| TerminalPrivilegePromptEvent::Visible {
            prompt: TerminalPrivilegePrompt::GenericPassword {
                prompt_text: "Password:".into(),
            },
            retry,
        };
        let mut styled = TerminalPrivilegePromptStream::default();
        let mut events = Vec::new();
        let cell = oxideterm_terminal_engine::screen::cell::Cell::default();
        for (left, right) in [
            ("12:34", " INFO"),
            ("Pass", "word:"),
            ("Sorry,", " try again."),
            ("P", "assword:"),
            ("done", "!"),
        ] {
            styled.push_styled_line(&[(left, cell.clone()), (right, cell.clone())], &mut events);
        }
        assert_eq!(
            events,
            [
                visible(false),
                visible(true),
                TerminalPrivilegePromptEvent::Dismissed
            ]
        );
        for chunk_size in [1, 7, 1024, output.len()] {
            let mut stream = Feed::default();
            let events: Vec<_> = output
                .as_bytes()
                .chunks(chunk_size)
                .flat_map(|chunk| stream.observe(chunk))
                .collect();
            assert_eq!(
                events,
                [
                    visible(false),
                    visible(true),
                    TerminalPrivilegePromptEvent::Dismissed
                ]
            );
        }
    }

    #[test]
    fn stream_emits_each_prompt_at_the_matching_chunk_once() {
        let password = TerminalPrivilegePrompt::GenericPassword {
            prompt_text: "Password:".into(),
        };
        let sudo = TerminalPrivilegePrompt::Sudo {
            username: Some("deploy".into()),
            prompt_text: "[sudo] password for deploy:".into(),
        };
        for (case, chunks, prompt_chunk, prompt) in [
            (
                "split label",
                vec!["\x1b]633;C\x07Pass".to_string(), "word:".into()],
                1,
                password.clone(),
            ),
            (
                "fullwidth colon",
                vec!["密码".into(), "：".into()],
                1,
                TerminalPrivilegePrompt::GenericPassword {
                    prompt_text: "密码：".into(),
                },
            ),
            (
                "trailing spaces",
                vec!["Password:   ".into(), " ".into()],
                0,
                password.clone(),
            ),
            (
                "split CSI with Unicode payload",
                vec!["\x1b[31;中文".into(), "mPassword:".into()],
                1,
                password.clone(),
            ),
            (
                "split OSC terminator",
                vec!["\x1b]633;C\x1b".into(), "\\Password:".into()],
                1,
                password,
            ),
            (
                "sudo without input",
                vec!["[sudo] password for deploy:".into()],
                0,
                sudo.clone(),
            ),
            (
                "long line",
                vec![format!(
                    "{}[sudo] password for deploy:",
                    " ".repeat(MAX_PROMPT_LINE_BYTES * 2)
                )],
                0,
                sudo,
            ),
        ] {
            let mut stream = Feed::default();
            for (index, chunk) in chunks.iter().enumerate() {
                let expected = if index == prompt_chunk {
                    vec![TerminalPrivilegePromptEvent::Visible {
                        prompt: prompt.clone(),
                        retry: false,
                    }]
                } else {
                    vec![]
                };
                assert_eq!(
                    stream.observe(chunk.as_bytes()),
                    expected,
                    "{case}: chunk {index}"
                );
            }
        }
    }

    #[test]
    fn stream_ignores_colon_heavy_logs_and_preserves_localized_prompts() {
        let mut stream = Feed::default();
        assert!(
            stream
                .observe(b"time:12:34:56 level:info module:terminal message:healthy\n")
                .is_empty()
        );
        for label in [
            "PASSWORD",
            "Passwort",
            "Contraseña",
            "SENHA",
            "Mot de passe",
            "пароль",
            "密 码",
            "口令",
            "パスワード",
            "암호",
        ] {
            let prompt = format!("{label}：");
            let record = format!("12:34:56 Ａ：日志\r\n{prompt}\r\n");
            let mut events = Vec::new();
            TerminalPrivilegePromptStream::default().push_lines(
                &record,
                &["12:34:56 Ａ：日志\r\n".len(), record.len()],
                false,
                &mut events,
            );
            // The existing Korean suffix rule accepts an omitted sudo username.
            let expected = if label == "암호" {
                TerminalPrivilegePrompt::Sudo {
                    username: None,
                    prompt_text: prompt,
                }
            } else {
                TerminalPrivilegePrompt::GenericPassword {
                    prompt_text: prompt,
                }
            };
            assert_eq!(
                events,
                [TerminalPrivilegePromptEvent::Visible {
                    prompt: expected,
                    retry: false,
                }],
                "{label}"
            );
        }
    }

    #[test]
    fn classifier_rejects_result_lines_and_non_password_colons() {
        for line in [
            "[sudo] password for failed:",
            "OxideTerm Unicode workload:",
            "time:12:34:56:",
        ] {
            assert!(detect_terminal_privilege_prompt(line).is_none(), "{line}");
        }
    }
}
