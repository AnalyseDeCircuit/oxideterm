// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! HTTP client proxy policy and shared TCP dialing through SOCKS5 or HTTP CONNECT.

#[cfg(feature = "app")]
mod credentials;
#[cfg(feature = "app")]
mod http;
#[cfg(feature = "app")]
mod policy;
#[cfg(feature = "app")]
mod runtime;
#[cfg(feature = "app")]
mod settings;
pub mod tcp;

#[cfg(feature = "app")]
pub use credentials::ApplicationProxyCredentialProvider;
#[cfg(feature = "app")]
pub use http::{configure_http_client_builder, ensure_rustls_crypto_provider};
#[cfg(feature = "app")]
pub use policy::{
    ApplicationProxyAuth, ApplicationProxyError, ApplicationProxyPolicy, ApplicationProxyProtocol,
    CustomApplicationProxy,
};
#[cfg(feature = "app")]
pub use runtime::{
    application_http_client, application_http_client_builder,
    configure_application_http_client_builder, set_application_proxy_policy,
};
#[cfg(feature = "app")]
pub use settings::{
    application_proxy_policy_from_settings, configure_update_http_client_builder,
    install_application_proxy_policy_from_settings, shared_proxy_policy_from_settings,
};

#[cfg(all(test, feature = "app"))]
mod tests;
