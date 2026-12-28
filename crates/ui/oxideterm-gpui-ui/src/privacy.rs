// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MASKED_PLACEHOLDER: &str = "••••••";
pub const MASKED_ENDPOINT: &str = "•••@••••••";

static PRIVACY_MODE_ENABLED: AtomicBool = AtomicBool::new(false);
static PRIVACY_REDACT_TERMINAL_SECRETS: AtomicBool = AtomicBool::new(true);
static PRIVACY_REDACT_TERMINAL_ENDPOINTS: AtomicBool = AtomicBool::new(false);
static PRIVACY_MASK_DASHBOARD_NAMES: AtomicBool = AtomicBool::new(false);
static PRIVACY_MASK_SFTP_FILES: AtomicBool = AtomicBool::new(false);
static PRIVACY_MASK_LOCAL_FILES: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TerminalRedactionConfig {
    pub redact_secrets: bool,
    pub redact_endpoints: bool,
}

impl TerminalRedactionConfig {
    pub const fn is_active(self) -> bool {
        self.redact_secrets || self.redact_endpoints
    }
}

/// Updates the process-wide runtime display flag for Privacy Mode.
/// This state is intentionally session-only and never persisted.
pub fn set_privacy_mode(enabled: bool) {
    PRIVACY_MODE_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn privacy_mode_enabled() -> bool {
    PRIVACY_MODE_ENABLED.load(Ordering::Relaxed)
}

/// Updates runtime terminal render-layer redaction flags from settings.
pub fn set_privacy_terminal_redaction(redact_secrets: bool, redact_endpoints: bool) {
    PRIVACY_REDACT_TERMINAL_SECRETS.store(redact_secrets, Ordering::Relaxed);
    PRIVACY_REDACT_TERMINAL_ENDPOINTS.store(redact_endpoints, Ordering::Relaxed);
}

/// Returns the effective terminal render-layer redaction policy.
/// Inactive whenever Privacy Mode itself is off.
pub fn privacy_terminal_redaction() -> TerminalRedactionConfig {
    if !privacy_mode_enabled() {
        return TerminalRedactionConfig {
            redact_secrets: false,
            redact_endpoints: false,
        };
    }
    TerminalRedactionConfig {
        redact_secrets: PRIVACY_REDACT_TERMINAL_SECRETS.load(Ordering::Relaxed),
        redact_endpoints: PRIVACY_REDACT_TERMINAL_ENDPOINTS.load(Ordering::Relaxed),
    }
}

/// Updates runtime surface-masking options (Dashboard names, SFTP files/paths,
/// and Local File Manager files/paths) from persisted settings.
pub fn set_privacy_surface_options(
    mask_dashboard_names: bool,
    mask_sftp_files: bool,
    mask_local_files: bool,
) {
    PRIVACY_MASK_DASHBOARD_NAMES.store(mask_dashboard_names, Ordering::Relaxed);
    PRIVACY_MASK_SFTP_FILES.store(mask_sftp_files, Ordering::Relaxed);
    PRIVACY_MASK_LOCAL_FILES.store(mask_local_files, Ordering::Relaxed);
}

pub fn privacy_mask_dashboard_names() -> bool {
    privacy_mode_enabled() && PRIVACY_MASK_DASHBOARD_NAMES.load(Ordering::Relaxed)
}

pub fn privacy_mask_sftp_files() -> bool {
    privacy_mode_enabled() && PRIVACY_MASK_SFTP_FILES.load(Ordering::Relaxed)
}

pub fn privacy_mask_local_files() -> bool {
    privacy_mode_enabled() && PRIVACY_MASK_LOCAL_FILES.load(Ordering::Relaxed)
}

/// Masks a file or folder entry name while preserving navigational dots.
pub fn mask_filename(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() || matches!(trimmed, "." | ".." | "/") {
        return name.to_string();
    }
    MASKED_PLACEHOLDER.to_string()
}

/// Masks a single breadcrumb path segment while preserving bare root `/`.
pub fn mask_path_segment(segment: &str, is_root: bool) -> String {
    if is_root && segment == "/" {
        "/".to_string()
    } else if segment.is_empty() {
        String::new()
    } else {
        MASKED_PLACEHOLDER.to_string()
    }
}

/// Masks every non-root segment in a POSIX or Windows path for compact inputs.
pub fn mask_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return trimmed.to_string();
    }
    let sep = if trimmed.contains('\\') && !trimmed.contains('/') {
        '\\'
    } else {
        '/'
    };
    let leading_sep = trimmed.starts_with(sep);
    let mut parts: Vec<&str> = trimmed
        .split(sep)
        .filter(|segment| !segment.is_empty())
        .collect();
    if parts.is_empty() {
        return sep.to_string();
    }
    for part in &mut parts {
        *part = MASKED_PLACEHOLDER;
    }
    let joined = parts.join(&sep.to_string());
    if leading_sep {
        format!("{sep}{joined}")
    } else {
        joined
    }
}

pub fn mask_if_privacy_endpoint(endpoint: &str) -> String {
    if privacy_mode_enabled() {
        mask_endpoint(endpoint)
    } else {
        endpoint.to_string()
    }
}

pub fn mask_if_privacy_text(text: &str) -> String {
    if privacy_mode_enabled() {
        mask_text_endpoints(text)
    } else {
        text.to_string()
    }
}

pub fn mask_if_privacy_display_name(name: &str, host: Option<&str>) -> String {
    if privacy_mode_enabled() {
        mask_display_name(name, host)
    } else {
        name.to_string()
    }
}

/// Masks an endpoint, host:port, serial path, or jump-host chain (`a → b`).
pub fn mask_endpoint(endpoint: &str) -> String {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains(" → ") {
        return trimmed
            .split(" → ")
            .map(mask_single_endpoint)
            .collect::<Vec<_>>()
            .join(" → ");
    }
    if trimmed.contains(" -> ") {
        return trimmed
            .split(" -> ")
            .map(mask_single_endpoint)
            .collect::<Vec<_>>()
            .join(" -> ");
    }
    mask_single_endpoint(trimmed)
}

fn mask_single_endpoint(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let masked = if rest.contains('@') {
            MASKED_ENDPOINT
        } else {
            MASKED_PLACEHOLDER
        };
        return format!("{scheme}://{masked}");
    }
    if trimmed.contains('@') {
        return MASKED_ENDPOINT.to_string();
    }
    MASKED_PLACEHOLDER.to_string()
}

/// Returns true when a label or token itself looks like a network endpoint, IP,
/// domain name, URI, or `user@host` credential rather than a human alias.
pub fn looks_like_endpoint_or_host(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.contains("://") {
        return true;
    }
    if let Some((user, host)) = trimmed.split_once('@')
        && !user.is_empty()
        && !host.is_empty()
        && !user.chars().any(char::is_whitespace)
        && !host.chars().any(char::is_whitespace)
    {
        return true;
    }
    if trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    // Strip optional `[ipv6]:port` or `host:port` suffix before inspecting the host part.
    let (host_part, has_port) = split_optional_port(trimmed);
    if host_part.parse::<Ipv4Addr>().is_ok() || host_part.parse::<Ipv6Addr>().is_ok() {
        return true;
    }
    if has_port && is_ascii_hostname(host_part) {
        return true;
    }
    // Domain-like dotted hostname (e.g. `prod-db.company.com`, `api.internal`).
    if host_part.contains('.') && is_dotted_domain(host_part) {
        return true;
    }
    // Serial device paths on Unix (`/dev/ttyUSB0`) or Windows (`COM3`).
    if host_part.starts_with("/dev/") || is_windows_com_port(host_part) {
        return true;
    }
    false
}

/// Masks a connection display name when it exposes an IP, domain, URI, `user@host`,
/// or matches/embeds the connection's host address, while preserving clean human
/// aliases such as "Prod Web-01".
pub fn mask_display_name(name: &str, host: Option<&str>) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return MASKED_PLACEHOLDER.to_string();
    }
    if looks_like_endpoint_or_host(trimmed) {
        return mask_single_endpoint(trimmed);
    }
    if let Some(host) = host.map(str::trim).filter(|h| !h.is_empty()) {
        if trimmed.eq_ignore_ascii_case(host) {
            return MASKED_PLACEHOLDER.to_string();
        }
        if host.len() >= 4 && trimmed.contains(host) {
            let replaced = trimmed.replace(host, MASKED_PLACEHOLDER);
            return mask_text_endpoints(&replaced);
        }
    }
    mask_text_endpoints(trimmed)
}

/// Masks embedded IP, domain, URI, or `user@host` tokens inside composite labels
/// (such as tab titles, window titles, or terminal target chips) while leaving
/// ordinary words and delimiters readable.
pub fn mask_text_endpoints(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some(&(start, ch)) = chars.peek() {
        if ch.is_whitespace() {
            out.push(ch);
            chars.next();
            continue;
        }
        let mut end = start + ch.len_utf8();
        chars.next();
        while let Some(&(idx, next_ch)) = chars.peek() {
            if next_ch.is_whitespace() {
                break;
            }
            end = idx + next_ch.len_utf8();
            chars.next();
        }
        let token = &text[start..end];
        out.push_str(&mask_token_preserving_wrappers(token));
    }
    out
}

fn mask_token_preserving_wrappers(token: &str) -> String {
    let lead_trim = |c: char| matches!(c, '(' | '[' | '{' | '<' | '"' | '\'' | '（' | '【');
    let trail_trim = |c: char| {
        matches!(
            c,
            ')' | ']' | '}' | '>' | '"' | '\'' | ',' | ';' | '）' | '】'
        )
    };
    let prefix_len = token
        .char_indices()
        .find(|&(_, c)| !lead_trim(c))
        .map_or(token.len(), |(i, _)| i);
    let after_prefix = &token[prefix_len..];
    let suffix_start = after_prefix
        .char_indices()
        .rev()
        .find(|&(_, c)| !trail_trim(c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let core = &after_prefix[..suffix_start];
    if core.is_empty() {
        return token.to_string();
    }
    // Keep bracketed IPv6 literals intact (e.g. `[::1]:22` or `[fe80::1]`).
    let candidate = if token.starts_with('[') && (token.ends_with(']') || token.contains("]:")) {
        token
    } else {
        core
    };
    if looks_like_endpoint_or_host(candidate) {
        if candidate == token {
            return mask_single_endpoint(candidate);
        }
        return format!(
            "{}{}{}",
            &token[..prefix_len],
            mask_single_endpoint(core),
            &after_prefix[suffix_start..]
        );
    }
    token.to_string()
}

fn split_optional_port(s: &str) -> (&str, bool) {
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((addr, after)) = rest.split_once(']') {
            if let Some(port) = after.strip_prefix(':')
                && !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
            {
                return (addr, true);
            }
            if after.is_empty() {
                return (addr, false);
            }
        }
        return (s, false);
    }
    // Only split `host:port` when there is a single colon (avoid splitting IPv6).
    if let Some((host, port)) = s.rsplit_once(':')
        && !host.contains(':')
        && !host.is_empty()
        && !port.is_empty()
        && port.len() <= 5
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok()
    {
        return (host, true);
    }
    (s, false)
}

fn is_ascii_hostname(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_')
        && s.bytes().any(|b| b.is_ascii_alphanumeric())
}

fn is_dotted_domain(s: &str) -> bool {
    let labels: Vec<&str> = s.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    if !labels.iter().all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }) {
        return false;
    }
    let tld = labels.last().copied().unwrap_or_default();
    tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_windows_com_port(s: &str) -> bool {
    let upper = s.to_ascii_uppercase();
    upper
        .strip_prefix("COM")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

const KNOWN_SECRET_PREFIXES: &[(&str, usize)] = &[
    ("github_pat_", 20),
    ("sk-ant-", 16),
    ("sk-proj-", 16),
    ("sk_live_", 16),
    ("sk_test_", 16),
    ("rk_live_", 16),
    ("rk_test_", 16),
    ("glpat-", 16),
    ("xoxb-", 16),
    ("xoxp-", 16),
    ("xoxa-", 16),
    ("xoxr-", 16),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("AKIA", 20),
    ("ASIA", 20),
    ("AIza", 24),
    ("npm_", 20),
    ("pypi-", 20),
    ("sk-", 20),
    ("hf_", 20),
    ("gsk_", 20),
];

const SENSITIVE_KEY_MARKERS: &[&str] = &[
    "PASSWORD",
    "PASSWD",
    "SECRET",
    "TOKEN",
    "API_KEY",
    "APIKEY",
    "ACCESS_KEY",
    "PRIVATE_KEY",
    "AUTH_KEY",
    "CLIENT_SECRET",
    "DB_PASS",
    "PGPASSWORD",
    "MYSQL_PWD",
    "DATABASE_URL",
    "CONNECTION_STRING",
];

/// Scans a single line of text and returns sorted, merged UTF-8 byte ranges
/// covering secrets (API keys, Bearer/Basic auth, JWTs, `KEY=value` secret
/// assignments, inline URI passwords) and optionally network endpoints.
///
/// Designed for zero-regex, single-pass scanning on visible terminal rows and
/// clipboard redaction without mutating underlying terminal buffers.
pub fn find_sensitive_spans(
    text: &str,
    redact_secrets: bool,
    redact_endpoints: bool,
) -> Vec<Range<usize>> {
    if text.is_empty() || (!redact_secrets && !redact_endpoints) {
        return Vec::new();
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut prev_word: Option<&str> = None;

    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let token = &text[start..i];
        let (core, core_start, core_end) = trim_token_wrappers(token, start);

        if redact_secrets {
            // 1. Authorization header value right after `Bearer` or `Basic`.
            if let Some(prev) = prev_word
                && (prev.eq_ignore_ascii_case("bearer") || prev.eq_ignore_ascii_case("basic"))
                && core.len() >= 8
                && is_secret_value_token(core)
            {
                ranges.push(core_start..core_end);
            }

            // 2. Inline URI credentials (`scheme://user:password@host`).
            if let Some(password_range) = find_uri_password_range(core, core_start) {
                ranges.push(password_range);
            }

            // 3. `KEY=value` or `KEY:value` inline secret assignments.
            if let Some(value_range) = find_assignment_secret_range(token, start) {
                ranges.push(value_range);
            } else if let Some(prev) = prev_word
                && is_colon_sensitive_key(prev)
                && !core.is_empty()
                && core != "null"
                && core != "true"
                && core != "false"
                && core != "\"\""
                && core != "''"
            {
                // YAML / JSON / header form: `password: mysecret` or `"api_key": "xyz"`
                let (val_start, val_end) = strip_quotes(core, core_start, core_end);
                if val_end > val_start {
                    ranges.push(val_start..val_end);
                }
            }

            // 4. Known secret token prefixes and JWTs anywhere inside the token.
            if is_jwt(core) || matches_known_secret_prefix(core) {
                ranges.push(core_start..core_end);
            } else if let Some(eq_pos) = core.find('=') {
                let rhs = &core[eq_pos + 1..];
                let rhs_start = core_start + eq_pos + 1;
                let (val_start, val_end) = strip_quotes(rhs, rhs_start, core_end);
                let val = &text[val_start..val_end];
                if is_jwt(val) || matches_known_secret_prefix(val) {
                    ranges.push(val_start..val_end);
                }
            }
        }

        if redact_endpoints && !core.is_empty() {
            let candidate =
                if token.starts_with('[') && (token.ends_with(']') || token.contains("]:")) {
                    (token, start, i)
                } else {
                    (core, core_start, core_end)
                };
            if looks_like_endpoint_or_host(candidate.0) {
                ranges.push(candidate.1..candidate.2);
            } else if let Some(eq_pos) = core.find('=') {
                let rhs = &core[eq_pos + 1..];
                let rhs_start = core_start + eq_pos + 1;
                let (val_start, val_end) = strip_quotes(rhs, rhs_start, core_end);
                if val_end > val_start && looks_like_endpoint_or_host(&text[val_start..val_end]) {
                    ranges.push(val_start..val_end);
                }
            }
        }

        prev_word = Some(token);
    }

    merge_ranges(ranges)
}

/// Replaces all sensitive spans in multi-line text with `••••••` while keeping
/// line breaks, command names, and non-sensitive structure intact.
pub fn redact_sensitive_text(text: &str, redact_secrets: bool, redact_endpoints: bool) -> String {
    if text.is_empty() || (!redact_secrets && !redact_endpoints) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for chunk in text.split_inclusive('\n') {
        let (line, newline) = match chunk.strip_suffix('\n') {
            Some(stripped) => match stripped.strip_suffix('\r') {
                Some(cr) => (cr, "\r\n"),
                None => (stripped, "\n"),
            },
            None => (chunk, ""),
        };
        let spans = find_sensitive_spans(line, redact_secrets, redact_endpoints);
        if spans.is_empty() {
            out.push_str(line);
        } else {
            let mut cursor = 0;
            for span in spans {
                out.push_str(&line[cursor..span.start]);
                out.push_str(MASKED_PLACEHOLDER);
                cursor = span.end;
            }
            out.push_str(&line[cursor..]);
        }
        out.push_str(newline);
    }
    out
}

fn trim_token_wrappers(token: &str, base: usize) -> (&str, usize, usize) {
    let lead_trim = |c: char| matches!(c, '(' | '[' | '{' | '<' | '"' | '\'' | '`' | '（' | '【');
    let trail_trim = |c: char| {
        matches!(
            c,
            ')' | ']' | '}' | '>' | '"' | '\'' | '`' | ',' | ';' | '）' | '】'
        )
    };
    let prefix_len = token
        .char_indices()
        .find(|&(_, c)| !lead_trim(c))
        .map_or(token.len(), |(idx, _)| idx);
    let after_prefix = &token[prefix_len..];
    let suffix_end = after_prefix
        .char_indices()
        .rev()
        .find(|&(_, c)| !trail_trim(c))
        .map_or(0, |(idx, c)| idx + c.len_utf8());
    let core = &after_prefix[..suffix_end];
    let start = base + prefix_len;
    let end = start + suffix_end;
    (core, start, end)
}

fn strip_quotes(slice: &str, start: usize, end: usize) -> (usize, usize) {
    let mut s = start;
    let mut e = end;
    let mut cur = slice;
    while cur.len() >= 2
        && ((cur.starts_with('"') && cur.ends_with('"'))
            || (cur.starts_with('\'') && cur.ends_with('\''))
            || (cur.starts_with('`') && cur.ends_with('`')))
    {
        s += 1;
        e -= 1;
        cur = &cur[1..cur.len() - 1];
    }
    if cur.starts_with('"') || cur.starts_with('\'') || cur.starts_with('`') {
        s += 1;
    }
    if e > s && (cur.ends_with('"') || cur.ends_with('\'') || cur.ends_with('`')) {
        e -= 1;
    }
    (s, e)
}

fn matches_known_secret_prefix(core: &str) -> bool {
    KNOWN_SECRET_PREFIXES.iter().any(|&(prefix, min_len)| {
        core.len() >= min_len
            && core.starts_with(prefix)
            && core[prefix.len()..]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/' | b'+'))
    })
}

fn is_jwt(core: &str) -> bool {
    if core.len() < 30 || !core.starts_with("eyJ") {
        return false;
    }
    let mut parts = core.split('.');
    let (Some(a), Some(b), Some(c), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let valid_seg = |s: &str, min: usize| {
        s.len() >= min
            && s.bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-' || ch == b'_')
    };
    valid_seg(a, 10) && valid_seg(b, 10) && valid_seg(c, 10)
}

fn is_secret_value_token(s: &str) -> bool {
    s.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=' | b'~')
    })
}

fn is_sensitive_key_name(key: &str) -> bool {
    let trimmed = key.trim_matches(|c: char| matches!(c, '-' | '"' | '\'' | '`'));
    if trimmed.len() < 5 || trimmed.len() > 64 {
        return false;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return false;
    }
    let upper = trimmed.to_ascii_uppercase().replace('-', "_");
    SENSITIVE_KEY_MARKERS
        .iter()
        .any(|marker| upper.contains(marker))
}

fn is_colon_sensitive_key(token: &str) -> bool {
    let Some(without_colon) = token.strip_suffix(':') else {
        return false;
    };
    is_sensitive_key_name(without_colon)
}

fn find_assignment_secret_range(token: &str, base: usize) -> Option<Range<usize>> {
    let eq = token.find('=')?;
    let key = &token[..eq];
    if !is_sensitive_key_name(key) {
        return None;
    }
    let raw_rhs = &token[eq + 1..];
    let rhs_base = base + eq + 1;
    let (_, core_start, core_end) = trim_token_wrappers(raw_rhs, rhs_base);
    let (val_start, val_end) = strip_quotes(
        &token[(core_start - base)..(core_end - base)],
        core_start,
        core_end,
    );
    if val_end <= val_start {
        return None;
    }
    let val = &token[(val_start - base)..(val_end - base)];
    // Ignore obvious empty/placeholder/variable-reference values such as `$TOKEN`.
    if val.starts_with('$') || val == "true" || val == "false" || val == "null" {
        return None;
    }
    Some(val_start..val_end)
}

fn find_uri_password_range(core: &str, core_start: usize) -> Option<Range<usize>> {
    let scheme_end = core.find("://")? + 3;
    let rest = &core[scheme_end..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let at = authority.rfind('@')?;
    let userinfo = &authority[..at];
    let colon = userinfo.find(':')?;
    let pass_start = core_start + scheme_end + colon + 1;
    let pass_end = core_start + scheme_end + at;
    (pass_end > pass_start).then_some(pass_start..pass_end)
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    if ranges.len() <= 1 {
        return ranges;
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_endpoint_hides_credentials_hosts_schemes_and_jump_chains() {
        assert_eq!(mask_endpoint("root@192.168.10.25:22"), MASKED_ENDPOINT);
        assert_eq!(mask_endpoint("10.0.1.5:2222"), MASKED_PLACEHOLDER);
        assert_eq!(
            mask_endpoint("ssh://admin@prod.company.com:22"),
            format!("ssh://{MASKED_ENDPOINT}")
        );
        assert_eq!(
            mask_endpoint("ops@bastion.corp:22 → root@10.0.1.5:22"),
            format!("{MASKED_ENDPOINT} → {MASKED_ENDPOINT}")
        );
        assert_eq!(
            mask_endpoint("127.0.0.1:8080 -> 10.0.0.5:5432"),
            format!("{MASKED_PLACEHOLDER} -> {MASKED_PLACEHOLDER}")
        );
        assert_eq!(mask_endpoint(""), "");
    }

    #[test]
    fn mask_display_name_preserves_human_aliases_and_masks_raw_or_embedded_hosts() {
        // Human aliases stay recognizable while screen sharing.
        assert_eq!(
            mask_display_name("生产 Web-01", Some("10.0.1.5")),
            "生产 Web-01"
        );
        assert_eq!(
            mask_display_name("Tokyo Bastion", Some("bastion.example.com")),
            "Tokyo Bastion"
        );

        // Unnamed or raw host/IP/domain/URI names are masked.
        assert_eq!(
            mask_display_name("192.168.10.25", Some("192.168.10.25")),
            MASKED_PLACEHOLDER
        );
        assert_eq!(
            mask_display_name("prod-db.company.com", Some("prod-db.company.com")),
            MASKED_PLACEHOLDER
        );
        assert_eq!(
            mask_display_name("root@10.0.1.5:22", Some("10.0.1.5")),
            MASKED_ENDPOINT
        );
        assert_eq!(
            mask_display_name("internal-box", Some("internal-box")),
            MASKED_PLACEHOLDER
        );

        // Embedded IPs/domains inside composite labels are masked in place.
        assert_eq!(
            mask_display_name("生产库 (10.0.1.5)", Some("10.0.1.5")),
            format!("生产库 ({MASKED_PLACEHOLDER})")
        );
        assert_eq!(
            mask_text_endpoints("SFTP · root@prod.company.com"),
            format!("SFTP · {MASKED_ENDPOINT}")
        );
        assert_eq!(
            mask_text_endpoints("SSH · [2001:db8::1]:2222"),
            format!("SSH · {MASKED_PLACEHOLDER}")
        );
    }

    #[test]
    fn redact_sensitive_text_masks_secrets_and_optional_endpoints_without_corrupting_normal_lines()
    {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signature123456";
        let input = format!(
            "export OPENAI_API_KEY=sk-proj-1234567890abcdef123456\n\
             Authorization: Bearer tok_live_secret_value_99\n\
             token: {jwt}\n\
             postgres://admin:s3cr3tPass@10.24.100.101:5432/prod\n\
             echo $OPENAI_API_KEY && ls -la /var/log/nginx\n"
        );

        let secrets_only = redact_sensitive_text(&input, true, false);
        assert_eq!(
            secrets_only,
            format!(
                "export OPENAI_API_KEY={MASKED_PLACEHOLDER}\n\
                 Authorization: Bearer {MASKED_PLACEHOLDER}\n\
                 token: {MASKED_PLACEHOLDER}\n\
                 postgres://admin:{MASKED_PLACEHOLDER}@10.24.100.101:5432/prod\n\
                 echo $OPENAI_API_KEY && ls -la /var/log/nginx\n"
            )
        );

        let secrets_and_endpoints = redact_sensitive_text(&input, true, true);
        assert_eq!(
            secrets_and_endpoints,
            format!(
                "export OPENAI_API_KEY={MASKED_PLACEHOLDER}\n\
                 Authorization: Bearer {MASKED_PLACEHOLDER}\n\
                 token: {MASKED_PLACEHOLDER}\n\
                 {MASKED_PLACEHOLDER}\n\
                 echo $OPENAI_API_KEY && ls -la /var/log/nginx\n"
            )
        );
    }
}
