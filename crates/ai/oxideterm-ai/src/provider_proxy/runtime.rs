use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use anyhow::{Result, anyhow, ensure};
use oxideterm_network_proxy::{
    self as network, ApplicationProxyAuth as Auth, ApplicationProxyCredentialProvider,
    ApplicationProxyPolicy as Policy, ApplicationProxyProtocol, CustomApplicationProxy,
};
use oxideterm_settings::PersistedSettings;
use parking_lot::RwLock;
use reqwest::Client;
use tokio::sync::OnceCell;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{Mode, Protocol, ProviderProxy};
use crate::AiProviderKeyStore;

// Bind the opaque reference to the destination as well as the provider. Copying a
// settings field to a different proxy must never forward an existing password.
fn account(id: &str, config: &ProviderProxy, reference: Uuid) -> String {
    let scope = serde_json::json!([
        id,
        config.protocol,
        config.host,
        config.port,
        config.username
    ]);
    Uuid::new_v5(&reference, scope.to_string().as_bytes()).to_string()
}

pub fn save_password(
    id: &str,
    config: &ProviderProxy,
    password: Zeroizing<String>,
) -> Result<Uuid> {
    ensure!(
        config.mode == Mode::Custom
            && config.auth
            && config.valid_endpoint()
            && !id.is_empty()
            && !password.is_empty()
            && (config.protocol != Protocol::Socks5 || password.len() <= 255),
        "invalid AI proxy credentials"
    );
    let reference = Uuid::new_v4();
    AiProviderKeyStore::proxy_store()
        .store_provider_key_to_os(&account(id, config, reference), password.as_str())
        .map_err(|_| anyhow!("failed to store AI proxy password"))?;
    Ok(reference)
}

pub fn delete_password(id: &str, config: &ProviderProxy) -> Result<()> {
    if let Some(reference) = config.password_ref {
        AiProviderKeyStore::proxy_store()
            .delete_from_os(&account(id, config, reference))
            .map_err(|_| anyhow!("failed to remove AI proxy password"))?;
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq)]
enum Route {
    Direct,
    System,
    Shared(Arc<Policy>),
    Custom(ProviderProxy),
    Invalid,
}

#[derive(Clone)]
struct Pool {
    route: Route,
    standard: OnceCell<Client>,
    search: OnceCell<Client>,
}

impl Pool {
    fn new(route: Route) -> Self {
        Self {
            route,
            standard: OnceCell::new(),
            search: OnceCell::new(),
        }
    }

    async fn get(&self, id: &str, search: bool) -> Result<Client> {
        let cell = if search { &self.search } else { &self.standard };
        let client = cell
            .get_or_try_init(|| async {
                let policy;
                let route = match &self.route {
                    Route::Direct => &Policy::Direct,
                    Route::System => &Policy::System,
                    Route::Shared(policy) => policy.as_ref(),
                    Route::Invalid => anyhow::bail!("invalid AI provider proxy settings"),
                    Route::Custom(config) => {
                        ensure!(
                            config.valid_endpoint(),
                            "invalid AI provider proxy address or username"
                        );
                        let auth = if config.auth {
                            let reference = config
                                .password_ref
                                .ok_or_else(|| anyhow!("AI proxy password is not saved"))?;
                            let account = account(id, config, reference);
                            let password = tokio::task::spawn_blocking(move || {
                                AiProviderKeyStore::proxy_store()
                                    .load_provider_key_from_os(&account, &|_| {})
                            })
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .flatten()
                            .ok_or_else(|| anyhow!("AI proxy password unavailable"))?;
                            Auth::Password {
                                username: config.username.clone(),
                                password,
                            }
                        } else {
                            Auth::None
                        };
                        policy = custom_policy(config, auth)?;
                        &policy
                    }
                };
                let builder = network::configure_http_client_builder(Client::builder(), route)
                    .map_err(|_| anyhow!("AI provider proxy unavailable"))?;
                build_client(builder, search)
            })
            .await?;
        Ok(client.clone())
    }
}

fn custom_policy(config: &ProviderProxy, auth: Auth) -> Result<Policy> {
    Ok(Policy::Custom(CustomApplicationProxy {
        protocol: match config.protocol {
            Protocol::Http => ApplicationProxyProtocol::HttpConnect,
            Protocol::Https => ApplicationProxyProtocol::HttpsConnect,
            Protocol::Socks5 => ApplicationProxyProtocol::Socks5,
        },
        host: config.host.clone(),
        port: config.port.parse()?,
        auth,
        remote_dns: config.remote_dns,
        no_proxy: config.no_proxy.clone(),
    }))
}

fn build_client(builder: reqwest::ClientBuilder, search: bool) -> Result<Client> {
    // Redirects can forward arbitrary credential headers to another origin.
    let builder = if search {
        builder.redirect(reqwest::redirect::Policy::none())
    } else {
        builder
    };
    builder
        .build()
        .map_err(|_| anyhow!("failed to create AI provider proxy client"))
}

/// Only the writer of a successful preferences change can retire a credential.
/// A settings reload in a second window must never delete another window's key.
pub fn retired_passwords(
    previous: &PersistedSettings,
    current: &PersistedSettings,
) -> Vec<(String, ProviderProxy)> {
    previous
        .ai
        .providers
        .iter()
        .filter_map(|provider| {
            let config = ProviderProxy::read(provider);
            let reference = config.password_ref?;
            let id = crate::provider_id(provider)?;
            let retained = current.ai.providers.iter().any(|next| {
                crate::provider_id(next).as_ref() == Some(&id)
                    && ProviderProxy::read(next).password_ref == Some(reference)
            });
            (!retained).then_some((id, config))
        })
        .collect()
}

type Pools = HashMap<String, Arc<Pool>>;
static POOLS: LazyLock<RwLock<Pools>> = LazyLock::new(Default::default);

pub fn configure(
    settings: &PersistedSettings,
    credentials: &impl ApplicationProxyCredentialProvider,
) {
    let routes = provider_routes(settings, credentials);
    reconcile(&mut POOLS.write(), routes);
}

fn provider_routes(
    settings: &PersistedSettings,
    credentials: &impl ApplicationProxyCredentialProvider,
) -> HashMap<String, Route> {
    let mut shared = None;
    let mut routes = HashMap::new();
    for provider in &settings.ai.providers {
        let Some(id) = crate::provider_id(provider) else {
            continue;
        };
        if provider.get("proxy").is_none() {
            continue;
        }
        let config = ProviderProxy::read(provider);
        let route = match config.mode {
            Mode::Application => continue,
            Mode::Direct => Route::Direct,
            Mode::System => Route::System,
            Mode::Shared => Route::Shared(Arc::clone(shared.get_or_insert_with(|| {
                Arc::new(network::shared_proxy_policy_from_settings(
                    settings,
                    credentials,
                ))
            }))),
            Mode::Custom => Route::Custom(config),
            Mode::Invalid => Route::Invalid,
        };
        routes.insert(id, route);
    }
    routes
}

fn reconcile(pools: &mut Pools, routes: HashMap<String, Route>) {
    pools.retain(|id, pool| routes.get(id) == Some(&pool.route));
    for (id, route) in routes {
        pools
            .entry(id)
            .or_insert_with(|| Arc::new(Pool::new(route)));
    }
}

pub(crate) fn clear_pools() {
    for pool in POOLS.write().values_mut() {
        // Keep routing intact even when an in-flight request still owns the old pool.
        let pool = Arc::make_mut(pool);
        pool.standard.take();
        pool.search.take();
    }
}

async fn resolve(id: Option<&str>, search: bool) -> Result<Client> {
    if let Some(id) = id {
        let pool = POOLS.read().get(id).cloned();
        if let Some(pool) = pool {
            return pool.get(id, search).await;
        }
    }
    if search {
        build_client(network::application_http_client_builder()?, true)
    } else {
        Ok(network::application_http_client()?)
    }
}

pub(crate) async fn client(
    id: Option<&str>,
    headers: Option<&crate::SharedAiProviderHeaders>,
) -> Result<Client> {
    resolve(id, headers.is_some_and(|h| !h.is_empty())).await
}

pub(crate) async fn web_client(id: &str) -> Result<Client> {
    resolve(Some(id), true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_settings::{
        SettingsUpstreamProxyAuth, SettingsUpstreamProxyConfig, SettingsUpstreamProxyProtocol,
    };
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    struct Credentials;
    impl ApplicationProxyCredentialProvider for Credentials {
        fn application_proxy_password(
            &self,
            keychain_id: &str,
        ) -> Result<Zeroizing<String>, network::ApplicationProxyError> {
            assert_eq!(keychain_id, "test-slot");
            Ok(Zeroizing::new("pass".to_string()))
        }
    }

    #[tokio::test]
    async fn provider_proxy_reuses_authenticated_connection_and_isolates_other_routes() {
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let direct = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/models", direct.local_addr().unwrap());
        let mut settings = PersistedSettings::default();
        settings.network.upstream_proxy = Some(SettingsUpstreamProxyConfig {
            protocol: SettingsUpstreamProxyProtocol::HttpConnect,
            host: "127.0.0.1".into(),
            port: proxy.local_addr().unwrap().port(),
            auth: SettingsUpstreamProxyAuth::Password {
                username: "user".into(),
                keychain_id: Some("test-slot".into()),
            },
            remote_dns: true,
            no_proxy: String::new(),
        });
        settings.ai.providers = vec![
            serde_json::json!({"id":"one","type":"openai","proxy":{"mode":"shared"}}),
            serde_json::json!({"id":"two","type":"openai","proxy":{"mode":"direct"}}),
        ];
        let mut pools = Pools::new();
        reconcile(&mut pools, provider_routes(&settings, &Credentials));
        // The proxy accepts only one TCP connection. Both requests must use that socket.
        let serve = |listener: TcpListener, proxy: bool| async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            for _ in 0..if proxy { 2 } else { 1 } {
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                assert!(line.starts_with(if proxy {
                    "GET http://127.0.0.1:"
                } else {
                    "GET /models "
                }));
                let mut auth = None;
                loop {
                    line.clear();
                    assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if line
                        .to_ascii_lowercase()
                        .starts_with("proxy-authorization:")
                    {
                        auth = Some(line.split_once(':').unwrap().1.trim().to_owned());
                    }
                }
                assert_eq!(auth.as_deref(), proxy.then_some("Basic dXNlcjpwYXNz"));
                let body = if proxy { "proxy" } else { "local" };
                reader
                    .get_mut()
                    .write_all(
                        format!("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n{body}").as_bytes(),
                    )
                    .await
                    .unwrap();
            }
        };
        let upstream = tokio::spawn(serve(proxy, true));
        let origin = tokio::spawn(serve(direct, false));
        for (id, expected) in [("one", "proxy"), ("two", "local"), ("one", "proxy")] {
            reconcile(&mut pools, provider_routes(&settings, &Credentials));
            let client = pools[id].get(id, false).await.unwrap();
            let text = client
                .get(&url)
                .timeout(std::time::Duration::from_secs(3))
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap();
            assert_eq!(text, expected);
        }
        upstream.await.unwrap();
        origin.await.unwrap();
        settings.ai.providers[0]["proxy"] = serde_json::json!({"mode":"custom","host":"127.0.0.1","port":"8080","auth":true,"username":"user"});
        reconcile(&mut pools, provider_routes(&settings, &Credentials));
        assert_eq!(
            pools["one"]
                .get("one", false)
                .await
                .unwrap_err()
                .to_string(),
            "AI proxy password is not saved"
        );
    }
}
