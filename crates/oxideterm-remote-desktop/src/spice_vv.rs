// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{fs, io, path::Path};

use crate::{RemoteDesktopEndpoint, RemoteDesktopSecret};

const MAX_VV_FILE_BYTES: u64 = 256 * 1024;

/// Parsed fields imported from a virt-viewer `.vv` SPICE connection file.
#[derive(Eq, PartialEq)]
pub struct SpiceVvFile {
    pub host: String,
    pub port: Option<u16>,
    pub tls_port: Option<u16>,
    pub title: String,
    pub host_subject: String,
    pub ca_cert_pem: String,
    pub tls_ciphers: String,
    pub proxy: String,
    pub password: Option<RemoteDesktopSecret>,
    pub fullscreen: bool,
    pub enable_usbredir: bool,
    pub enable_smartcard: bool,
    pub enable_shared_folder: bool,
}

impl std::fmt::Debug for SpiceVvFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpiceVvFile")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls_port", &self.tls_port)
            .field("has_title", &!self.title.is_empty())
            .field("has_host_subject", &!self.host_subject.is_empty())
            .field("has_ca_cert", &!self.ca_cert_pem.is_empty())
            .field("has_tls_ciphers", &!self.tls_ciphers.is_empty())
            .field("has_proxy", &!self.proxy.is_empty())
            .field("has_password", &self.password.is_some())
            .field("fullscreen", &self.fullscreen)
            .field("enable_usbredir", &self.enable_usbredir)
            .field("enable_smartcard", &self.enable_smartcard)
            .field("enable_shared_folder", &self.enable_shared_folder)
            .finish()
    }
}

impl SpiceVvFile {
    pub fn read(path: &Path) -> io::Result<Self> {
        let meta = fs::metadata(path)?;
        if !meta.is_file() || meta.len() > MAX_VV_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "SPICE .vv file exceeds size limit",
            ));
        }
        let text = fs::read_to_string(path)?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> io::Result<Self> {
        let mut in_virt_viewer = false;
        let mut seen_virt_viewer = false;
        let mut kind: Option<String> = None;
        let mut host = String::new();
        let mut port = None;
        let mut tls_port = None;
        let mut title = String::new();
        let mut host_subject = String::new();
        let mut ca_cert_pem = String::new();
        let mut tls_ciphers = String::new();
        let mut proxy = String::new();
        let mut password = None;
        let mut fullscreen = false;
        let mut enable_usbredir = false;
        let mut enable_smartcard = false;
        let mut enable_shared_folder = false;

        for raw_line in text.lines() {
            let line = raw_line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let section = &line[1..line.len() - 1];
                in_virt_viewer = section.eq_ignore_ascii_case("virt-viewer");
                seen_virt_viewer |= in_virt_viewer;
                continue;
            }
            if !in_virt_viewer {
                continue;
            }
            let Some((raw_key, raw_value)) = line.split_once('=') else {
                continue;
            };
            let key = raw_key.trim().to_ascii_lowercase();
            let value = raw_value.trim();
            match key.as_str() {
                "type" => kind = Some(value.to_ascii_lowercase()),
                "host" => {
                    reject_controls(value)?;
                    host = value.to_string();
                }
                "port" => port = parse_optional_port(value)?,
                "tls-port" => tls_port = parse_optional_port(value)?,
                "title" => {
                    reject_controls(value)?;
                    title = value.to_string();
                }
                "host-subject" => {
                    reject_controls(value)?;
                    host_subject = value.to_string();
                }
                "ca" => {
                    ca_cert_pem = value.replace("\\n", "\n");
                }
                "tls-ciphers" => {
                    reject_controls(value)?;
                    tls_ciphers = value.to_string();
                }
                "proxy" => {
                    reject_controls(value)?;
                    proxy = value.to_string();
                }
                "password" => {
                    if !value.is_empty() {
                        password = Some(RemoteDesktopSecret::new(value.to_string()));
                    }
                }
                "fullscreen" => fullscreen = parse_vv_bool(value),
                "enable-usbredir" => enable_usbredir = parse_vv_bool(value),
                "enable-smartcard" => enable_smartcard = parse_vv_bool(value),
                "enable-shared-folder" | "shared-folder" => {
                    enable_shared_folder = parse_vv_bool(value);
                }
                _ => {}
            }
        }

        if !seen_virt_viewer || kind.as_deref() != Some("spice") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Not a SPICE [virt-viewer] file",
            ));
        }
        let primary_port = port.or(tls_port).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Missing SPICE port or tls-port")
        })?;
        let endpoint = RemoteDesktopEndpoint::new(host.clone(), primary_port);
        if endpoint.host.is_empty() || endpoint.format_authority().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid SPICE host",
            ));
        }

        Ok(Self {
            host,
            port,
            tls_port,
            title,
            host_subject,
            ca_cert_pem,
            tls_ciphers,
            proxy,
            password,
            fullscreen,
            enable_usbredir,
            enable_smartcard,
            enable_shared_folder,
        })
    }

    /// Primary port to populate in the connection form (prefers plain port, falls back to TLS port).
    pub fn primary_port(&self) -> u16 {
        self.port.or(self.tls_port).unwrap_or(5900)
    }
}

fn reject_controls(value: &str) -> io::Result<()> {
    if value.chars().any(|ch| ch.is_control()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "SPICE .vv value contains control characters",
        ));
    }
    Ok(())
}

fn parse_optional_port(value: &str) -> io::Result<Option<u16>> {
    if value.is_empty() || value == "0" || value == "-1" {
        return Ok(None);
    }
    let parsed = value
        .parse::<u16>()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid SPICE port number"))?;
    if parsed == 0 {
        return Ok(None);
    }
    Ok(Some(parsed))
}

fn parse_vv_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proxmox_spice_vv_and_redacts_secrets_in_debug() {
        let vv = "\
[virt-viewer]
type=spice
host=pve.example.test
port=5900
tls-port=61000
host-subject=OU=PVE Cluster Node,O=Proxmox Virtual Environment,CN=pve.example.test
ca=-----BEGIN CERTIFICATE-----\\nMIIB...\\n-----END CERTIFICATE-----
tls-ciphers=ECDHE-RSA-AES128-GCM-SHA256
proxy=http://pve.example.test:3128
title=VM 101 (ubuntu)
password=one-time-spice-ticket
fullscreen=1
enable-usbredir=1
enable-shared-folder=true
";
        let parsed = SpiceVvFile::parse(vv).unwrap();
        assert_eq!(parsed.host, "pve.example.test");
        assert_eq!(parsed.port, Some(5900));
        assert_eq!(parsed.tls_port, Some(61000));
        assert_eq!(parsed.title, "VM 101 (ubuntu)");
        assert!(parsed.ca_cert_pem.contains('\n'));
        assert_eq!(parsed.tls_ciphers, "ECDHE-RSA-AES128-GCM-SHA256");
        assert_eq!(parsed.proxy, "http://pve.example.test:3128");
        assert_eq!(
            parsed.password.as_ref().map(|p| p.expose_secret()),
            Some("one-time-spice-ticket")
        );
        assert!(parsed.fullscreen);
        assert!(parsed.enable_usbredir);
        assert!(parsed.enable_shared_folder);
        assert!(!format!("{parsed:?}").contains("one-time-spice-ticket"));
    }

    #[test]
    fn rejects_non_spice_vv_and_missing_ports() {
        assert!(SpiceVvFile::parse("[virt-viewer]\ntype=vnc\nhost=a\nport=5900\n").is_err());
        assert!(SpiceVvFile::parse("[virt-viewer]\ntype=spice\nhost=a\n").is_err());
    }
}
