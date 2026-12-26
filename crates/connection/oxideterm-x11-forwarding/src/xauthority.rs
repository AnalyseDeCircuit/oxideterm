// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::{
    X11AuthCookie, X11AuthProtocol, X11Display, X11DisplayTransport, X11ForwardingError, X11Result,
};

const FAMILY_INTERNET: u16 = 0;
const FAMILY_DECNET: u16 = 1;
const FAMILY_INTERNET6: u16 = 6;
const FAMILY_LOCAL: u16 = 256;
const FAMILY_WILD: u16 = 65535;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum X11AuthorityFamily {
    Internet,
    Decnet,
    Internet6,
    Local,
    Wild,
    Other(u16),
}

impl X11AuthorityFamily {
    pub fn from_code(code: u16) -> Self {
        match code {
            FAMILY_INTERNET => Self::Internet,
            FAMILY_DECNET => Self::Decnet,
            FAMILY_INTERNET6 => Self::Internet6,
            FAMILY_LOCAL => Self::Local,
            FAMILY_WILD => Self::Wild,
            other => Self::Other(other),
        }
    }

    pub fn code(self) -> u16 {
        match self {
            Self::Internet => FAMILY_INTERNET,
            Self::Decnet => FAMILY_DECNET,
            Self::Internet6 => FAMILY_INTERNET6,
            Self::Local => FAMILY_LOCAL,
            Self::Wild => FAMILY_WILD,
            Self::Other(code) => code,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct X11BinaryAuthorityEntry {
    pub family: X11AuthorityFamily,
    pub address: Vec<u8>,
    pub display_number: String,
    pub protocol: X11AuthProtocol,
    pub cookie: X11AuthCookie,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct X11AuthorityMatchContext {
    pub local_hostname: Option<String>,
    pub resolved_addresses: Vec<IpAddr>,
}

impl X11AuthorityMatchContext {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_local_hostname(mut self, hostname: impl Into<String>) -> Self {
        self.local_hostname = Some(hostname.into());
        self
    }

    pub fn with_resolved_address(mut self, address: IpAddr) -> Self {
        self.resolved_addresses.push(address);
        self
    }
}

// Parse the entire file even after finding a match: corrupt trailing records
// must reject the file just as they do for callers requesting all entries.
fn visit_authorities<'a>(
    bytes: &'a [u8],
    mut visit: impl FnMut(X11AuthorityFamily, &'a [u8], &'a [u8], X11AuthProtocol, &'a [u8]),
) -> X11Result<()> {
    let mut cursor = 0;
    while cursor < bytes.len() {
        let family = X11AuthorityFamily::from_code(read_u16(bytes, &mut cursor)?);
        let address = read_field(bytes, &mut cursor)?;
        let display = read_field(bytes, &mut cursor)?;
        let name = read_field(bytes, &mut cursor)?;
        let cookie = read_field(bytes, &mut cursor)?;
        let protocol = match X11AuthProtocol::parse(&String::from_utf8_lossy(name)) {
            Ok(protocol) => protocol,
            Err(X11ForwardingError::UnsupportedAuthProtocol(_)) => continue,
            Err(error) => return Err(error),
        };
        if cookie.is_empty() {
            return Err(X11ForwardingError::InvalidAuthCookie(
                "cookie bytes must not be empty".to_string(),
            ));
        }
        visit(family, address, display, protocol, cookie);
    }
    Ok(())
}

pub fn parse_xauthority_file(bytes: &[u8]) -> X11Result<Vec<X11BinaryAuthorityEntry>> {
    let mut entries = Vec::new();
    visit_authorities(bytes, |family, address, display, protocol, cookie| {
        entries.push(X11BinaryAuthorityEntry {
            family,
            address: address.to_vec(),
            display_number: String::from_utf8_lossy(display).into_owned(),
            protocol,
            cookie: X11AuthCookie::from_bytes(cookie.to_vec()).expect("validated cookie"),
        });
    })?;
    Ok(entries)
}

pub(crate) fn select_cookie(
    bytes: &[u8],
    display: &X11Display,
    context: &X11AuthorityMatchContext,
) -> X11Result<X11AuthCookie> {
    let number = display.display.to_string();
    let mut best = None;
    visit_authorities(bytes, |family, address, id, _, cookie| {
        if id == number.as_bytes()
            && let Some(score) = match_score(family, address, display, context)
            && best.is_none_or(|(previous, _)| score >= previous)
        {
            best = Some((score, cookie));
        }
    })?;
    let (_, cookie) = best.ok_or(X11ForwardingError::MissingAuthEntry)?;
    X11AuthCookie::from_bytes(cookie.to_vec())
}

pub fn select_xauthority_entry<'a>(
    entries: &'a [X11BinaryAuthorityEntry],
    display: &X11Display,
    context: &X11AuthorityMatchContext,
) -> Option<&'a X11BinaryAuthorityEntry> {
    let number = display.display.to_string();
    entries
        .iter()
        .filter(|entry| entry.display_number == number)
        .filter_map(|entry| {
            match_score(entry.family, &entry.address, display, context).map(|score| (score, entry))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, entry)| entry)
}

fn match_score(
    family: X11AuthorityFamily,
    address: &[u8],
    display: &X11Display,
    context: &X11AuthorityMatchContext,
) -> Option<u8> {
    match family {
        X11AuthorityFamily::Wild => Some(1),
        X11AuthorityFamily::Local => local_family_score(address, display, context),
        X11AuthorityFamily::Internet => {
            internet_family_score(address, display, context, IpFamily::V4)
        }
        X11AuthorityFamily::Internet6 => {
            internet_family_score(address, display, context, IpFamily::V6)
        }
        X11AuthorityFamily::Decnet | X11AuthorityFamily::Other(_) => None,
    }
}

fn local_family_score(
    address: &[u8],
    display: &X11Display,
    context: &X11AuthorityMatchContext,
) -> Option<u8> {
    if !display_looks_local(display) {
        return None;
    }

    if address.is_empty()
        || address == b"localhost"
        || context
            .local_hostname
            .as_deref()
            .is_some_and(|hostname| address == hostname.as_bytes())
    {
        Some(4)
    } else {
        // Some xauth files store the local hostname even when the caller did
        // not provide one. Prefer this over wildcard, but below exact IP hits.
        Some(2)
    }
}

fn internet_family_score(
    address: &[u8],
    display: &X11Display,
    context: &X11AuthorityMatchContext,
    family: IpFamily,
) -> Option<u8> {
    let expected = match family {
        IpFamily::V4 if address.len() == 4 => IpAddr::V4(Ipv4Addr::new(
            address[0], address[1], address[2], address[3],
        )),
        IpFamily::V6 if address.len() == 16 => {
            let mut bytes = [0u8; 16];
            bytes.copy_from_slice(address);
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };

    let host_ip = match &display.transport {
        X11DisplayTransport::Tcp { host } => host.parse::<IpAddr>().ok(),
        X11DisplayTransport::Unix | X11DisplayTransport::UnixSocket { .. } => None,
    };

    if host_ip == Some(expected) || context.resolved_addresses.contains(&expected) {
        Some(5)
    } else if display_looks_local(display) && expected.is_loopback() {
        Some(3)
    } else {
        None
    }
}

fn display_looks_local(display: &X11Display) -> bool {
    match &display.transport {
        X11DisplayTransport::Unix | X11DisplayTransport::UnixSocket { .. } => true,
        X11DisplayTransport::Tcp { host } => {
            matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1")
        }
    }
}

fn read_u16(bytes: &[u8], cursor: &mut usize) -> X11Result<u16> {
    let end = cursor
        .checked_add(2)
        .ok_or(X11ForwardingError::InvalidXauthRecord(
            "xauthority cursor overflow",
        ))?;
    let chunk = bytes
        .get(*cursor..end)
        .ok_or(X11ForwardingError::InvalidXauthRecord(
            "truncated xauthority record",
        ))?;
    *cursor = end;
    Ok(u16::from_be_bytes([chunk[0], chunk[1]]))
}

fn read_field<'a>(bytes: &'a [u8], cursor: &mut usize) -> X11Result<&'a [u8]> {
    let len = read_u16(bytes, cursor)? as usize;
    let end = cursor
        .checked_add(len)
        .ok_or(X11ForwardingError::InvalidXauthRecord(
            "xauthority field length overflow",
        ))?;
    let value = bytes
        .get(*cursor..end)
        .ok_or(X11ForwardingError::InvalidXauthRecord(
            "truncated xauthority field",
        ))?;
    *cursor = end;
    Ok(value)
}

#[derive(Clone, Copy)]
enum IpFamily {
    V4,
    V6,
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use super::*;

    #[test]
    fn parse_xauthority_redacts_cookies_skips_unsupported_and_rejects_truncated() {
        let mut bytes = Vec::new();
        push_record(
            &mut bytes,
            X11AuthorityFamily::Local,
            b"workstation",
            b"0",
            b"MIT-MAGIC-COOKIE-1",
            &[0xaa; 16],
        );
        push_record(
            &mut bytes,
            X11AuthorityFamily::Local,
            b"workstation",
            b"0",
            b"XDM-AUTHORIZATION-1",
            &[0xbb; 16],
        );

        let entries = parse_xauthority_file(&bytes).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].family, X11AuthorityFamily::Local);
        assert_eq!(entries[0].display_number, "0");
        assert!(!format!("{:?}", entries[0]).contains("aaaaaaaa"));

        let error = parse_xauthority_file(&[0, 0, 0, 10, 1, 2]).unwrap_err();
        assert!(matches!(
            error,
            X11ForwardingError::InvalidXauthRecord("truncated xauthority field")
        ));
    }

    #[test]
    fn select_xauthority_matches_exact_ip_local_hostname_ipv6_and_loopback() {
        // Exact IP family wins over wildcard.
        let mut exact_vs_wild = Vec::new();
        push_record(
            &mut exact_vs_wild,
            X11AuthorityFamily::Wild,
            b"",
            b"10",
            b"MIT-MAGIC-COOKIE-1",
            &[0xaa; 16],
        );
        push_record(
            &mut exact_vs_wild,
            X11AuthorityFamily::Internet,
            &[192, 168, 1, 12],
            b"10",
            b"MIT-MAGIC-COOKIE-1",
            &[0xbb; 16],
        );
        let entries = parse_xauthority_file(&exact_vs_wild).unwrap();
        let selected = select_xauthority_entry(
            &entries,
            &X11Display::parse("192.168.1.12:10").unwrap(),
            &X11AuthorityMatchContext::new(),
        )
        .unwrap();
        assert_eq!(selected.cookie.to_hex(), "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");

        let display = X11Display::parse("192.168.1.12:10").unwrap();
        assert_eq!(
            select_cookie(&exact_vs_wild, &display, &X11AuthorityMatchContext::new())
                .unwrap()
                .to_hex(),
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        );
        exact_vs_wild.push(0);
        assert!(matches!(
            select_cookie(&exact_vs_wild, &display, &X11AuthorityMatchContext::new()),
            Err(X11ForwardingError::InvalidXauthRecord(_))
        ));

        // Local unix display matches local hostname.
        let mut local = Vec::new();
        push_record(
            &mut local,
            X11AuthorityFamily::Local,
            b"workstation",
            b"0",
            b"MIT-MAGIC-COOKIE-1",
            &[0xbb; 16],
        );
        let entries = parse_xauthority_file(&local).unwrap();
        let selected = select_xauthority_entry(
            &entries,
            &X11Display::parse(":0").unwrap(),
            &X11AuthorityMatchContext::new().with_local_hostname("workstation"),
        )
        .unwrap();
        assert_eq!(selected.cookie.to_hex(), "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");

        // Resolved IPv6 address matches Internet6 records.
        let mut ipv6 = Vec::new();
        let v6_addr = Ipv6Addr::LOCALHOST.octets();
        push_record(
            &mut ipv6,
            X11AuthorityFamily::Internet6,
            &v6_addr,
            b"4",
            b"MIT-MAGIC-COOKIE-1",
            &[0xcc; 16],
        );
        let entries = parse_xauthority_file(&ipv6).unwrap();
        let selected = select_xauthority_entry(
            &entries,
            &X11Display::parse("xserver.local:4").unwrap(),
            &X11AuthorityMatchContext::new().with_resolved_address(IpAddr::V6(Ipv6Addr::LOCALHOST)),
        )
        .unwrap();
        assert_eq!(selected.cookie.to_hex(), "cccccccccccccccccccccccccccccccc");

        // Loopback IPv4 matches localhost displays.
        let mut loopback = Vec::new();
        push_record(
            &mut loopback,
            X11AuthorityFamily::Internet,
            &Ipv4Addr::LOCALHOST.octets(),
            b"0",
            b"MIT-MAGIC-COOKIE-1",
            &[0xdd; 16],
        );
        let entries = parse_xauthority_file(&loopback).unwrap();
        let selected = select_xauthority_entry(
            &entries,
            &X11Display::parse("localhost:0").unwrap(),
            &X11AuthorityMatchContext::new(),
        )
        .unwrap();
        assert_eq!(selected.cookie.to_hex(), "dddddddddddddddddddddddddddddddd");
    }

    fn push_record(
        output: &mut Vec<u8>,
        family: X11AuthorityFamily,
        address: &[u8],
        display_number: &[u8],
        protocol: &[u8],
        cookie: &[u8],
    ) {
        push_u16(output, family.code());
        push_field(output, address);
        push_field(output, display_number);
        push_field(output, protocol);
        push_field(output, cookie);
    }

    fn push_field(output: &mut Vec<u8>, value: &[u8]) {
        push_u16(output, value.len() as u16);
        output.extend_from_slice(value);
    }

    fn push_u16(output: &mut Vec<u8>, value: u16) {
        output.extend_from_slice(&value.to_be_bytes());
    }
}
