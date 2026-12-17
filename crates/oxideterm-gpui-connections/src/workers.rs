use std::{sync::Arc, time::Duration};

use oxideterm_ssh::{
    ConnectionConsumer, HostKeyStatus, ManagedKeyResolver, NativeSessionTreeConnectStep,
    NodeRouter, SshConfig, SshConnectionRegistry, SshTransportClient, check_host_key_with_route,
};
use oxideterm_terminal::{
    PRE_CONNECT_COMMAND_TIMEOUT, pre_connect_failure_message, run_pre_connect_command_cancellable,
};
use oxideterm_workspace::delivery::ActiveDeliverySender;

use crate::{
    entity::ProxyConnectPreflightContext,
    launch::{NativeSshPromptHandler, SshConnectionIntent, SshConnectionWorkerResult},
};

pub fn preflight(
    mut config: SshConfig,
    title: String,
    mut intent: SshConnectionIntent,
    tx: ActiveDeliverySender<SshConnectionWorkerResult>,
    managed_key_resolver: ManagedKeyResolver,
    i18n: oxideterm_i18n::I18n,
) {
    let host = config.host.clone();
    let port = config.port;
    let connect_timeout_seconds = config.timeout_secs;
    let upstream_proxy = config.upstream_proxy.take();
    let worker_config = config;
    let worker_title = title;
    let routed_preflight = worker_config.discovery_origin.is_some()
        || intent.uses_embedded_route(&worker_config)
        || (matches!(&intent, SshConnectionIntent::Mosh(_))
            && worker_config
                .proxy_chain
                .as_ref()
                .is_some_and(|chain| !chain.is_empty()));
    let prompt_handler = Arc::new(
        NativeSshPromptHandler::new(tx.clone())
            .for_discovery_open(worker_config.discovery_origin.as_ref()),
    );
    std::thread::spawn(move || {
        let mut worker_config = worker_config;
        if let Some(command) = worker_config.pre_connect_command.as_deref().filter(|_| {
            !matches!(&intent, SshConnectionIntent::Et(_)) || !worker_config.pre_connect_completed
        }) {
            let wake = tx.wake();
            if let Err(failure) =
                run_pre_connect_command_cancellable(command, PRE_CONNECT_COMMAND_TIMEOUT, || {
                    wake.is_stopped()
                })
            {
                if wake.is_stopped() {
                    return;
                }
                let _ = tx.send(SshConnectionWorkerResult::Preflight {
                    config: worker_config,
                    upstream_proxy,
                    title: worker_title,
                    intent,
                    host,
                    port,
                    checked_hop: None,
                    status: HostKeyStatus::Error {
                        message: pre_connect_failure_message(Some(&i18n), failure),
                    },
                });
                return;
            }
            // Host-key preflight already satisfied the gate for this attempt;
            // the node transport starts without repeating it.
            worker_config.pre_connect_completed = true;
        }
        let runtime = tokio::runtime::Runtime::new();
        let (mut checked_host, mut checked_port, checked_hop, mut status) = match &runtime {
            Ok(runtime) if routed_preflight => {
                // Keep the original launch available for the endpoint-specific approval prompt.
                let mut route_config = worker_config.clone();
                route_config.upstream_proxy = upstream_proxy.clone();
                runtime.block_on(
                    SshTransportClient::new(route_config)
                        .with_prompt_handler(prompt_handler)
                        .with_managed_key_resolver(managed_key_resolver)
                        .preflight_route_host_key_step(),
                )
            }
            // A direct ET endpoint accepted in the form is fingerprint-pinned for bootstrap.
            // Continue to its independent jumphost without re-prompting for the target.
            Ok(_)
                if matches!(&intent, SshConnectionIntent::Et(_))
                    && worker_config.expected_host_key_fingerprint.is_some() =>
            {
                (host.clone(), port, None, HostKeyStatus::Verified)
            }
            Ok(runtime) => (
                host.clone(),
                port,
                None,
                runtime.block_on(check_host_key_with_route(
                    &host,
                    port,
                    connect_timeout_seconds,
                    upstream_proxy.as_ref(),
                    worker_config.proxy_command.as_ref(),
                    worker_config.legacy_ssh_compatibility,
                    &worker_config.ssh_algorithms,
                )),
            ),
            Err(error) => (
                host.clone(),
                port,
                None,
                HostKeyStatus::Error {
                    message: format!("failed to initialize SSH runtime: {error}"),
                },
            ),
        };
        if matches!(status, HostKeyStatus::Verified)
            && let Ok(runtime) = &runtime
            && let SshConnectionIntent::Et(options) = &mut intent
            && let Some(jump) = &mut options.jumphost
            && jump.ssh.expected_host_key_fingerprint.is_none()
        {
            // This check owns no connection lease; ET bootstrap owns both authenticated endpoints.
            checked_host = jump.ssh.host.clone();
            checked_port = jump.ssh.port;
            jump.checking_host_key = true;
            status = runtime.block_on(check_host_key_with_route(
                &checked_host,
                checked_port,
                jump.ssh.timeout_secs,
                None,
                None,
                jump.ssh.legacy_ssh_compatibility,
                &jump.ssh.ssh_algorithms,
            ));
            if matches!(status, HostKeyStatus::Verified) {
                jump.checking_host_key = false;
            }
        }
        let _ = tx.send(SshConnectionWorkerResult::Preflight {
            config: worker_config,
            upstream_proxy,
            title: worker_title,
            intent,
            host: checked_host,
            port: checked_port,
            checked_hop,
            status,
        });
    });
}

pub fn preflight_tree_step(
    router: NodeRouter,
    step: NativeSessionTreeConnectStep,
    mut preflight_context: ProxyConnectPreflightContext,
    tx: ActiveDeliverySender<SshConnectionWorkerResult>,
    i18n: oxideterm_i18n::I18n,
) {
    let Some(snapshot) = router.node_runtime_snapshot(&step.node_id) else {
        let _ = tx.send(SshConnectionWorkerResult::SessionTreePreflight {
            context: preflight_context,
            status: HostKeyStatus::Error {
                message: i18n.t("sessions.saved_next_hop.not_found"),
            },
        });
        return;
    };
    let parent_id = snapshot.parent_id;
    let connect_timeout_seconds = snapshot.config.timeout_secs;
    let legacy_compatibility = snapshot.config.legacy_ssh_compatibility;
    let algorithms = snapshot.config.ssh_algorithms;
    let proxy_command = snapshot.config.proxy_command;
    let gate = snapshot
        .config
        .pre_connect_command
        .filter(|_| parent_id.is_none() && !snapshot.config.pre_connect_completed)
        .map(zeroize::Zeroizing::new);
    // The worker may start after the UI has finished handing off the preceding hop.
    let parent_handoff = parent_id
        .as_ref()
        .and_then(|parent| router.connection_id_for_node(parent))
        .and_then(|id| router.lease_connection_handoff(&id));
    std::thread::spawn(move || {
        let _parent_handoff = parent_handoff;
        // A restored root may depend on a local command to establish its route.
        if let Some(command) = gate {
            let wake = tx.wake();
            if let Err(failure) = run_pre_connect_command_cancellable(
                command.as_str(),
                PRE_CONNECT_COMMAND_TIMEOUT,
                || wake.is_stopped(),
            ) {
                let _ = tx.send(SshConnectionWorkerResult::SessionTreePreflight {
                    context: preflight_context,
                    status: HostKeyStatus::Error {
                        message: pre_connect_failure_message(Some(&i18n), failure),
                    },
                });
                return;
            }
        }
        let status = match tokio::runtime::Runtime::new() {
            Ok(runtime) => runtime.block_on(async {
                match parent_id {
                    Some(parent_id) => {
                        let consumer = ConnectionConsumer::NodeRouter(format!(
                            "preflight:{}:{}",
                            preflight_context.generation, step.node_id.0
                        ));
                        match router
                            .lease_connection_wait(
                                &parent_id,
                                consumer,
                                Duration::from_secs(connect_timeout_seconds),
                            )
                            .await
                        {
                            Ok(parent) => {
                                let status = parent
                                    .handle()
                                    .preflight_host_key_via_direct_tcpip(
                                        &step.host,
                                        step.port,
                                        connect_timeout_seconds,
                                        legacy_compatibility,
                                        &algorithms,
                                    )
                                    .await;
                                // The plan keeps the jump alive across host-key confirmation and child authentication.
                                preflight_context.parent_lease = Some(parent);
                                status
                            }
                            Err(error) => HostKeyStatus::Error {
                                message: error.to_string(),
                            },
                        }
                    }
                    None => {
                        // Inspect the same route that the transport will use.
                        check_host_key_with_route(
                            &step.host,
                            step.port,
                            connect_timeout_seconds,
                            preflight_context.upstream_proxy.as_ref(),
                            proxy_command.as_ref(),
                            legacy_compatibility,
                            &algorithms,
                        )
                        .await
                    }
                }
            }),
            Err(error) => HostKeyStatus::Error {
                message: format!("failed to initialize SSH runtime: {error}"),
            },
        };
        let _ = tx.send(SshConnectionWorkerResult::SessionTreePreflight {
            context: preflight_context,
            status,
        });
    });
}

pub fn test_ssh(
    config: SshConfig,
    tx: ActiveDeliverySender<SshConnectionWorkerResult>,
    managed_key_resolver: ManagedKeyResolver,
) {
    std::thread::spawn(move || {
        let result = match tokio::runtime::Runtime::new() {
            Ok(runtime) => {
                let prompt_handler = Arc::new(NativeSshPromptHandler::new(tx.clone()));
                runtime
                    .block_on(
                        SshTransportClient::new(config)
                            .with_prompt_handler(prompt_handler)
                            .with_managed_key_resolver(managed_key_resolver)
                            .test_connection(),
                    )
                    .map_err(|error| error.to_string())
            }
            Err(error) => Err(format!("failed to initialize SSH runtime: {error}")),
        };
        let _ = tx.send(SshConnectionWorkerResult::Test { result });
    });
}

async fn open_sftp_endpoint(
    config: SshConfig,
    registry: &SshConnectionRegistry,
    consumer: &ConnectionConsumer,
    prompt: Arc<NativeSshPromptHandler>,
    resolver: ManagedKeyResolver,
) -> Result<oxideterm_ssh::SshConnectionHandle, String> {
    let handle = SshTransportClient::new(config)
        .with_prompt_handler(prompt)
        .with_managed_key_resolver(resolver)
        .connect_dedicated_node_with_registry(registry.clone(), consumer.clone())
        .await
        .map_err(|error| error.to_string())?;
    if let Err(error) = handle.acquire_sftp().await {
        registry.release(handle.connection_id(), consumer);
        return Err(error.to_string());
    }
    Ok(handle)
}

pub fn connect_standalone_sftp(
    config: SshConfig,
    endpoint_id: String,
    saved_profile_id: Option<String>,
    title: String,
    initial_remote_path: Option<String>,
    tx: ActiveDeliverySender<SshConnectionWorkerResult>,
    resolver: ManagedKeyResolver,
    registry: SshConnectionRegistry,
    runtime: &tokio::runtime::Runtime,
) {
    let consumer = ConnectionConsumer::Sftp(format!("standalone-tab:{endpoint_id}"));
    let prompt = Arc::new(NativeSshPromptHandler::new(tx.clone()));
    runtime.spawn(async move {
        let result = open_sftp_endpoint(config, &registry, &consumer, prompt, resolver).await;
        let connection_id = result
            .as_ref()
            .ok()
            .map(|handle| handle.connection_id().to_owned());
        if tx
            .send(SshConnectionWorkerResult::StandaloneSftpConnected {
                endpoint_id,
                saved_profile_id,
                title,
                initial_remote_path,
                consumer: consumer.clone(),
                result,
            })
            .is_err()
            && let Some(id) = connection_id
        {
            // No runtime could adopt this consumer after the window released the flow.
            registry.release(&id, &consumer);
        }
    });
}

pub fn connect_standalone_sftp_pair(
    primary: SshConfig,
    secondary: SshConfig,
    launch: crate::launch::PendingStandaloneSftpPairLaunch,
    tx: ActiveDeliverySender<SshConnectionWorkerResult>,
    resolver: ManagedKeyResolver,
    registry: SshConnectionRegistry,
    runtime: &tokio::runtime::Runtime,
) {
    let primary_endpoint_id = launch.saved_profile_id.clone();
    let secondary_endpoint_id = format!("{}:secondary", launch.saved_profile_id);
    let primary_consumer =
        ConnectionConsumer::Sftp(format!("standalone-tab:{primary_endpoint_id}:primary"));
    let secondary_consumer =
        ConnectionConsumer::Sftp(format!("standalone-tab:{primary_endpoint_id}:secondary"));
    let prompt = Arc::new(NativeSshPromptHandler::new(tx.clone()));
    runtime.spawn(async move {
        let result = async {
            let first = open_sftp_endpoint(
                primary,
                &registry,
                &primary_consumer,
                prompt.clone(),
                resolver.clone(),
            )
            .await?;
            match open_sftp_endpoint(secondary, &registry, &secondary_consumer, prompt, resolver)
                .await
            {
                Ok(second) => Ok((first, second)),
                Err(error) => {
                    registry.release(first.connection_id(), &primary_consumer);
                    Err(error)
                }
            }
        }
        .await;
        let ids = result.as_ref().ok().map(|(first, second)| {
            (
                first.connection_id().to_owned(),
                second.connection_id().to_owned(),
            )
        });
        if tx
            .send(SshConnectionWorkerResult::StandaloneSftpPairConnected {
                saved_profile_id: launch.saved_profile_id,
                title: launch.title,
                primary_endpoint_id,
                secondary_endpoint_id,
                primary_initial_remote_path: launch.primary_initial_remote_path,
                secondary_initial_remote_path: launch.secondary_initial_remote_path,
                primary_consumer: primary_consumer.clone(),
                secondary_consumer: secondary_consumer.clone(),
                result,
            })
            .is_err()
            && let Some((first, second)) = ids
        {
            registry.release(&first, &primary_consumer);
            registry.release(&second, &secondary_consumer);
        }
    });
}

pub fn test_standalone_sftp(
    config: SshConfig,
    tx: ActiveDeliverySender<SshConnectionWorkerResult>,
    managed_key_resolver: ManagedKeyResolver,
    registry: SshConnectionRegistry,
    runtime: &tokio::runtime::Runtime,
) {
    let prompt_handler = Arc::new(NativeSshPromptHandler::new(tx.clone()));
    let consumer = ConnectionConsumer::Sftp(format!("standalone-test:{}", uuid::Uuid::new_v4()));
    runtime.spawn(async move {
        let client = SshTransportClient::new(config)
            .with_prompt_handler(prompt_handler)
            .with_managed_key_resolver(managed_key_resolver);
        let result = match client
            .connect_dedicated_node_with_registry(registry.clone(), consumer.clone())
            .await
        {
            Ok(handle) => {
                let result = handle
                    .acquire_sftp()
                    .await
                    .map(|_| ())
                    .map_err(|error| error.to_string());
                registry.release(handle.connection_id(), &consumer);
                result
            }
            Err(error) => Err(error.to_string()),
        };
        let _ = tx.send(SshConnectionWorkerResult::Test { result });
    });
}
