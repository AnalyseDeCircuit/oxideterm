use crate::{HelperConnectOptions, HelperEndpoint, HelperSecret, HelperTransportSecurity};
use http::Uri;
use rustls_pki_types::{CertificateDer, pem::PemObject};
use std::collections::BTreeMap;

/// Identifies a field without exposing its contents (the host and password are tickets).
#[derive(Debug, thiserror::Error)]
#[error("invalid SPICE virt-viewer configuration: {0}")]
pub struct ProxmoxConfigError(pub(crate) &'static str);

pub(crate) fn vv_fields(input: &str) -> Result<BTreeMap<&str, &str>, ProxmoxConfigError> {
    if input.len() > 1024 * 1024 {
        return Err(ProxmoxConfigError("file too large"));
    }
    let mut fields = BTreeMap::new();
    let mut section = false;
    for line in input.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line == "[virt-viewer]";
            continue;
        }
        if !section || line.starts_with('#') || line.starts_with(';') || line.is_empty() {
            continue;
        }
        let (key, val) = line
            .split_once('=')
            .ok_or(ProxmoxConfigError("key/value syntax"))?;
        let key = key.trim();
        if fields.insert(key, val.trim()).is_some() {
            return Err(ProxmoxConfigError("duplicate connection field"));
        }
    }
    Ok(fields)
}

pub(crate) struct ParsedProxy {
    pub host: String,
    pub port: u16,
    pub https: bool,
    pub username: Option<String>,
    pub password: Option<HelperSecret>,
}

pub(crate) fn proxy_address(value: &str) -> Result<ParsedProxy, ProxmoxConfigError> {
    let proxy: Uri = value.parse().map_err(|_| ProxmoxConfigError("proxy"))?;
    let authority = proxy.authority().ok_or(ProxmoxConfigError("proxy"))?;
    let https = match proxy.scheme_str() {
        Some("http") => false,
        Some("https") => true,
        _ => return Err(ProxmoxConfigError("proxy")),
    };
    if !matches!(proxy.path(), "" | "/") || proxy.query().is_some() {
        return Err(ProxmoxConfigError("proxy"));
    }
    let auth_str = authority.as_str();
    let (userinfo, hostport) = match auth_str.rsplit_once('@') {
        Some((user_part, host_part)) => (Some(user_part), host_part),
        None => (None, auth_str),
    };
    let (username, password) = match userinfo {
        Some(raw) => {
            if raw.is_empty() {
                return Err(ProxmoxConfigError("proxy credentials"));
            }
            match raw.split_once(':') {
                Some((u, p)) => (Some(u.to_owned()), Some(HelperSecret::new(p))),
                None => (Some(raw.to_owned()), Some(HelperSecret::new(""))),
            }
        }
        None => (None, None),
    };
    let proxy_host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']');
    let default_port = if https { 443 } else { 80 };
    let proxy_port = match hostport.strip_prefix(authority.host()) {
        Some("") => default_port,
        Some(s) => s
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|p| *p != 0)
            .ok_or(ProxmoxConfigError("proxy port"))?,
        None => return Err(ProxmoxConfigError("proxy")),
    };
    if proxy_host.is_empty() {
        return Err(ProxmoxConfigError("proxy host"));
    }
    Ok(ParsedProxy {
        host: proxy_host.to_owned(),
        port: proxy_port,
        https,
        username,
        password,
    })
}
impl HelperConnectOptions {
    /// Reads the SPICE connection fields emitted by Proxmox. File lifetime belongs to the caller.
    pub fn from_proxmox_vv(input: &str) -> Result<Self, ProxmoxConfigError> {
        let fields = vv_fields(input)?;
        let field = |key: &'static str| {
            fields
                .get(key)
                .copied()
                .filter(|s| !s.is_empty())
                .ok_or(ProxmoxConfigError(key))
        };
        if field("type")? != "spice" {
            return Err(ProxmoxConfigError("type"));
        }
        let proxy = proxy_address(field("proxy")?)?;
        let tls_port = field("tls-port")?
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or(ProxmoxConfigError("tls-port"))?;
        let pem = field("ca")?.replace("\\n", "\n");
        let roots = CertificateDer::pem_slice_iter(pem.as_bytes())
            .map(|der| der.map(|der| der.to_vec()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ProxmoxConfigError("ca"))?;
        if roots.is_empty() {
            return Err(ProxmoxConfigError("ca"));
        }
        Ok(Self {
            endpoint: HelperEndpoint::HttpConnect {
                proxy_host: proxy.host,
                proxy_port: proxy.port,
                target: HelperSecret::new(field("host")?),
                tls_port,
                https: proxy.https,
                username: proxy.username,
                password: proxy.password,
            },
            transport_security: HelperTransportSecurity::TlsSubject {
                host_subject: field("host-subject")?.to_owned(),
                root_certificates_der: roots,
            },
            ticket: HelperSecret::new(field("password")?),
            sasl: None,
            request_migration_tickets: false,
            subscriptions: Default::default(),
            max_clipboard_bytes: None,
            tls_ciphers: None,
        })
    }
}
impl crate::HelperMigrationTarget {
    pub fn from_proxmox_vv(input: &str) -> Result<Self, ProxmoxConfigError> {
        let options = HelperConnectOptions::from_proxmox_vv(input)?;
        Ok(Self {
            endpoint: options.endpoint,
            ticket: options.ticket,
            transport_security: options.transport_security,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxmox_vv_separates_route_ticket_guest_password_and_certificate_identity() {
        let file = "[virt-viewer]\ntype=spice\nproxy=http://[::1]:3128\nhost=pvespiceproxy:test::route\ntls-port=61001\nport=-1\nhost-subject=O=Cluster,CN=node1\nca=-----BEGIN CERTIFICATE-----\\nAQID\\n-----END CERTIFICATE-----\\n\npassword=guest-ticket\ndelete-this-file=1\n";
        let options = HelperConnectOptions::from_proxmox_vv(file).unwrap();
        assert!(
            matches!(&options.endpoint,HelperEndpoint::HttpConnect{proxy_host,proxy_port:3128,tls_port:61001,target,https:false,username:None,password:None} if proxy_host=="::1" && target.expose()=="pvespiceproxy:test::route")
        );
        assert!(
            matches!(&options.transport_security,HelperTransportSecurity::TlsSubject{host_subject,root_certificates_der} if host_subject=="O=Cluster,CN=node1" && root_certificates_der==&[vec![1,2,3]])
        );
        assert_eq!(options.ticket.expose(), "guest-ticket");
        assert!(
            HelperConnectOptions::from_proxmox_vv(&file.replace("host-subject=", "unused="))
                .is_err()
        );
        assert!(HelperConnectOptions::from_proxmox_vv(&file.replace(":3128", ":invalid")).is_err());
    }
}
