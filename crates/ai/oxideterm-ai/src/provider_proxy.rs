//! A provider owns its route. Only a credential reference belongs in settings.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(not(target_family = "wasm"))]
mod runtime;
#[cfg(not(target_family = "wasm"))]
pub(crate) use runtime::{clear_pools, client, web_client};
#[cfg(not(target_family = "wasm"))]
pub use runtime::{configure, delete_password, retired_passwords, save_password};

#[derive(Default, Clone, Copy, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    #[default]
    Application,
    Direct,
    System,
    Shared,
    Custom,
    Invalid,
}

#[derive(Default, Clone, Copy, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Protocol {
    #[default]
    Http,
    Https,
    Socks5,
}

#[derive(Clone, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderProxy {
    pub mode: Mode,
    pub protocol: Protocol,
    pub host: String,
    pub port: String,
    pub auth: bool,
    pub username: String,
    pub remote_dns: bool,
    pub no_proxy: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password_ref: Option<uuid::Uuid>,
}

impl Default for ProviderProxy {
    fn default() -> Self {
        Self {
            mode: Mode::Application,
            protocol: Protocol::Http,
            host: String::new(),
            port: String::new(),
            auth: false,
            username: String::new(),
            remote_dns: true,
            no_proxy: String::new(),
            password_ref: None,
        }
    }
}

impl ProviderProxy {
    pub fn read(provider: &Value) -> Self {
        match provider.get("proxy") {
            None => Self::default(),
            Some(value) => value
                .get("mode")
                .and_then(|_| serde_json::from_value(value.clone()).ok())
                .unwrap_or_else(|| Self {
                    mode: Mode::Invalid,
                    ..Self::default()
                }),
        }
    }

    pub fn edit(provider: &mut Value, change: impl FnOnce(&mut Self)) {
        let previous = Self::read(provider);
        let mut next = previous.clone();
        change(&mut next);
        if !next.auth
            || previous.protocol != next.protocol
            || previous.host != next.host
            || previous.port != next.port
            || previous.username != next.username
        {
            next.password_ref = None;
        }
        if let Some(object) = provider.as_object_mut() {
            object.insert("proxy".into(), serde_json::json!(next));
        }
    }

    pub fn valid_host(host: &str) -> bool {
        let host = host.trim();
        !host.is_empty()
            && !host.contains(['/', '@', '?', '#', '\\', '%'])
            && !host.chars().any(|c| c.is_control() || c.is_whitespace())
            && (host.parse::<std::net::IpAddr>().is_ok() || url::Host::parse(host).is_ok())
    }

    pub fn valid_endpoint(&self) -> bool {
        Self::valid_host(&self.host)
            && self.port.parse::<u16>().is_ok_and(|p| p != 0)
            && (!self.auth
                || (!self.username.trim().is_empty()
                    && !self.username.chars().any(char::is_control)
                    && if self.protocol == Protocol::Socks5 {
                        self.username.len() <= 255
                    } else {
                        !self.username.contains(':')
                    }))
    }
}
