// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, Ordering};

pub const MASKED_PLACEHOLDER: &str = "••••••";
pub const MASKED_ENDPOINT: &str = "•••@••••••";

static PRIVACY_MODE_ENABLED: AtomicBool = AtomicBool::new(false);

/// Updates the process-wide runtime display flag for Privacy Mode.
/// This state is intentionally session-only and never persisted.
pub fn set_privacy_mode(enabled: bool) {
    PRIVACY_MODE_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn privacy_mode_enabled() -> bool {
    PRIVACY_MODE_ENABLED.load(Ordering::Relaxed)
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
}
