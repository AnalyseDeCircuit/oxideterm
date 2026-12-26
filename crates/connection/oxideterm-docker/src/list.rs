// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Container and pod listing for the connection form.

use k8s_openapi::api::core::v1::{Namespace, Pod};
use kube::api::{ListParams, ResourceExt};
use std::path::Path;

use crate::types::{
    ContainerDetails, ContainerEntry, ContainerError, ContainerMount, ContainerNetwork,
    ContainerPort, EngineInfo, EngineKind, EngineTarget, KUBE_ALL_NAMESPACES, PodContainerInfo,
};

/// Lists containers (all states) for docker-compatible engines, or pods for
/// the kube surface. Kube scoping mirrors kubectl: contexts without a
/// declared namespace address the "default" namespace only.
pub async fn list_containers(target: &EngineTarget) -> Result<Vec<ContainerEntry>, ContainerError> {
    let result = ListingRound::default().containers(target).await;
    match &result {
        Ok(entries) => tracing::debug!(
            engine_kind = match target {
                EngineTarget::DockerSocket { .. } => "docker",
                EngineTarget::Kube { .. } => "kube",
            },
            count = entries.len(),
            "listed containers"
        ),
        Err(error) => tracing::warn!(
            engine_kind = match target {
                EngineTarget::DockerSocket { .. } => "docker",
                EngineTarget::Kube { .. } => "kube",
            },
            error = %error,
            "failed to list containers"
        ),
    }
    result
}

/// Docker reports states in lowercase ("running", "exited") while kube
/// phases arrive capitalized; the table shows one uniform leading-capital
/// spelling, and every consumer compares case-insensitively.
fn capitalize_state(state: String) -> String {
    let mut chars = state.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => state,
    }
}

async fn list_docker_containers(socket_path: &str) -> Result<Vec<ContainerEntry>, ContainerError> {
    let docker = crate::engine::connect_daemon(socket_path)?;
    let options = bollard::query_parameters::ListContainersOptions {
        all: true,
        ..Default::default()
    };
    let summaries = docker
        .list_containers(Some(options))
        .await
        .map_err(|error| ContainerError::Engine(error.to_string()))?;
    // Rebuild the engine identity the discovery picker showed; a raw socket
    // path alone would collapse OrbStack/Colima/Podman into a generic label
    // and make multi-engine tab titles ambiguous.
    let engine = socket_engine(socket_path);
    Ok(summaries
        .into_iter()
        .filter_map(|summary| {
            let id = summary.id?;
            let name = summary
                .names
                .as_ref()
                .and_then(|names| names.first())
                // Docker prefixes the primary name with "/" in list output.
                .map(|name| name.trim_start_matches('/').to_string())
                .or_else(|| id.get(0..12).map(str::to_string))?;
            Some(ContainerEntry {
                engine: engine.clone(),
                pod_uid: None,
                id,
                name,
                image: summary.image.unwrap_or_default(),
                state: summary
                    .state
                    .map(|state| capitalize_state(state.to_string()))
                    .unwrap_or_default(),
                namespace: None,
                containers: Vec::new(),
            })
        })
        .collect())
}

fn socket_engine(socket_path: &str) -> std::sync::Arc<EngineInfo> {
    let socket_path = Path::new(socket_path);
    let candidate = crate::engine::docker_socket_engine(socket_path);
    let (kind, label) = candidate.unwrap_or((EngineKind::Docker, "Docker".to_string()));
    std::sync::Arc::new(EngineInfo {
        kind,
        label,
        socket_path: Some(socket_path.display().to_string()),
        kube_context: None,
        kube_context_namespace: None,
    })
}

/// Shared only by the namespace and pod reads of one form refresh.
#[derive(Clone, Default)]
pub struct ListingRound(
    std::sync::Arc<
        tokio::sync::OnceCell<(Option<String>, kube::Client, std::sync::Arc<EngineInfo>)>,
    >,
);
impl ListingRound {
    async fn client(
        &self,
        context: Option<&str>,
    ) -> Result<(kube::Client, std::sync::Arc<EngineInfo>), ContainerError> {
        let (name, client, engine) = self
            .0
            .get_or_try_init(|| async {
                let (client, _, engine) = crate::engine::load_client(context, true).await?;
                Ok::<_, ContainerError>((
                    context.map(str::to_owned),
                    client,
                    std::sync::Arc::new(engine.ok_or(ContainerError::KubeConfigUnavailable)?),
                ))
            })
            .await?;
        if name.as_deref() != context {
            return Err(ContainerError::KubeConfigUnavailable);
        }
        Ok((client.clone(), engine.clone()))
    }
    pub async fn namespaces(&self, context: Option<&str>) -> Result<Vec<String>, ContainerError> {
        let (client, _) = self.client(context).await?;
        let api: kube::Api<Namespace> = kube::Api::all(client);
        let mut names = Vec::new();
        let mut params = ListParams::default().limit(256);
        loop {
            let page = api.list(&params).await.map_err(kube_error)?;
            names.extend(
                page.items
                    .into_iter()
                    .filter_map(|n| n.metadata.name)
                    .filter(|n| !n.is_empty()),
            );
            let Some(cursor) = page.metadata.continue_.filter(|s| !s.is_empty()) else {
                break;
            };
            params = params.continue_token(&cursor);
        }
        names.sort();
        names.dedup();
        Ok(names)
    }
    pub async fn containers(
        &self,
        target: &EngineTarget,
    ) -> Result<Vec<ContainerEntry>, ContainerError> {
        match target {
            EngineTarget::DockerSocket { socket_path } => list_docker_containers(socket_path).await,
            EngineTarget::Kube { context, namespace } => {
                let (client, engine) = self.client(context.as_deref()).await?;
                let ns = if namespace.is_empty() {
                    "default"
                } else {
                    namespace.as_str()
                };
                let api: kube::Api<Pod> = if ns == KUBE_ALL_NAMESPACES {
                    kube::Api::all(client)
                } else {
                    kube::Api::namespaced(client, ns)
                };
                let mut params = ListParams::default().limit(256);
                let mut entries = Vec::new();
                loop {
                    let page = api.list(&params).await.map_err(kube_error)?;
                    entries.extend(
                        page.items
                            .into_iter()
                            .map(|pod| pod_entry(pod, &engine, ns)),
                    );
                    let Some(cursor) = page.metadata.continue_.filter(|s| !s.is_empty()) else {
                        break;
                    };
                    params = params.continue_token(&cursor);
                }
                Ok(entries)
            }
        }
    }
}

fn kube_error(error: kube::Error) -> ContainerError {
    if matches!(&error,kube::Error::Api(status) if status.code==403) {
        ContainerError::AccessDenied
    } else {
        ContainerError::Engine(error.to_string())
    }
}

pub async fn list_kube_namespaces(context: Option<&str>) -> Result<Vec<String>, ContainerError> {
    ListingRound::default().namespaces(context).await
}

fn pod_entry(pod: Pod, engine: &std::sync::Arc<EngineInfo>, namespace: &str) -> ContainerEntry {
    let name = pod.name_any();
    let namespace = pod.namespace().unwrap_or_else(|| namespace.to_string());
    let image = pod
        .spec
        .as_ref()
        .and_then(|spec| spec.containers.first())
        .and_then(|container| container.image.clone())
        .unwrap_or_default();
    // Phases arrive capitalized from the API; docker states are
    // normalized to the same spelling so the state column stays
    // uniform across engines.
    let state = pod
        .status
        .as_ref()
        .and_then(|status| status.phase.clone())
        .unwrap_or_default();
    // Spec-order containers back the multi-container picker; per
    // container states use the same capitalized spelling.
    let container_statuses: std::collections::HashMap<_, _> = pod
        .status
        .as_ref()
        .and_then(|s| s.container_statuses.as_deref())
        .unwrap_or_default()
        .iter()
        .map(|s| (s.name.as_str(), s))
        .collect();
    let containers = pod
        .spec
        .as_ref()
        .map(|spec| {
            spec.containers
                .iter()
                .map(|container| {
                    let state = container_statuses
                        .get(container.name.as_str())
                        .and_then(|status| status.state.as_ref())
                        .map(|state| {
                            if state.running.is_some() {
                                "Running"
                            } else if state.terminated.is_some() {
                                "Terminated"
                            } else {
                                state
                                    .waiting
                                    .as_ref()
                                    .and_then(|waiting| waiting.reason.as_deref())
                                    .unwrap_or("Waiting")
                            }
                        })
                        .unwrap_or_default()
                        .to_string();
                    PodContainerInfo {
                        name: container.name.clone(),
                        image: container.image.clone().unwrap_or_default(),
                        state,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    ContainerEntry {
        engine: engine.clone(),
        pod_uid: pod.metadata.uid,
        id: name.clone(),
        name,
        image,
        state,
        namespace: Some(namespace),
        containers,
    }
}

/// Resolve by stable name, but launch Docker by the current daemon ID.
pub async fn resolve_named(
    target: &EngineTarget,
    name: &str,
    saved_namespace: Option<&str>,
) -> Result<Option<ContainerEntry>, ContainerError> {
    if name.is_empty() || name.contains('/') {
        return Ok(None);
    }
    match target {
        EngineTarget::DockerSocket { socket_path } => {
            let docker = crate::engine::connect_daemon(socket_path)?;
            let response = match docker.inspect_container(name, None).await {
                Ok(value) => value,
                Err(bollard::errors::Error::DockerResponseServerError {
                    status_code: 404, ..
                }) => return Ok(None),
                Err(error) => return Err(ContainerError::Engine(error.to_string())),
            };
            let Some(id) = response.id else {
                return Ok(None);
            };
            if response
                .name
                .as_deref()
                .is_none_or(|n| n.trim_start_matches('/') != name)
            {
                return Ok(None);
            }
            Ok(Some(ContainerEntry {
                engine: socket_engine(socket_path),
                pod_uid: None,
                id,
                name: name.to_owned(),
                namespace: None,
                image: String::new(),
                state: String::new(),
                containers: vec![],
            }))
        }
        EngineTarget::Kube { context, namespace } => {
            let ns = if namespace == KUBE_ALL_NAMESPACES {
                let Some(ns) = saved_namespace else {
                    return Ok(None);
                };
                ns
            } else if namespace.is_empty() {
                "default"
            } else {
                namespace
            };
            if saved_namespace.is_some_and(|n| n != ns) {
                return Ok(None);
            }
            let (client, engine) = ListingRound::default().client(context.as_deref()).await?;
            let api: kube::Api<Pod> = kube::Api::namespaced(client, ns);
            Ok(api
                .get_opt(name)
                .await
                .map_err(kube_error)?
                .map(|pod| pod_entry(pod, &engine, ns)))
        }
    }
}

/// Starts a stopped Docker/Podman container by id.
pub async fn start_container(
    target: &EngineTarget,
    container_id: &str,
) -> Result<(), ContainerError> {
    let EngineTarget::DockerSocket { socket_path } = target else {
        return Err(ContainerError::Exec(
            "Starting stopped containers is only supported for Docker/Podman engines".to_string(),
        ));
    };
    let docker = crate::engine::connect_daemon(socket_path)?;
    docker
        .start_container(
            container_id,
            None::<bollard::query_parameters::StartContainerOptions>,
        )
        .await
        .map_err(|error| ContainerError::Engine(error.to_string()))
}

/// Reads the feature parameters of one container (volume mappings, published
/// ports, networks) shown in the connection form after a selection. The pin
/// selects which container of a multi-container pod the details describe;
/// Docker containers are already the target themselves.
pub async fn inspect_container(
    target: &EngineTarget,
    container_id: &str,
    pod_container: Option<&str>,
) -> Result<ContainerDetails, ContainerError> {
    match target {
        EngineTarget::DockerSocket { socket_path } => {
            inspect_docker_container(socket_path, container_id).await
        }
        EngineTarget::Kube { context, namespace } => {
            inspect_kube_pod(context.as_deref(), namespace, container_id, pod_container).await
        }
    }
}

async fn inspect_docker_container(
    socket_path: &str,
    container_id: &str,
) -> Result<ContainerDetails, ContainerError> {
    let docker = crate::engine::connect_daemon(socket_path)?;
    let response = docker
        .inspect_container(container_id, None)
        .await
        .map_err(|error| ContainerError::Engine(error.to_string()))?;
    let mounts = response
        .mounts
        .unwrap_or_default()
        .into_iter()
        .filter_map(|mount| {
            Some(ContainerMount {
                source: mount.source?,
                destination: mount.destination?,
            })
        })
        .collect();
    let ports = response
        .network_settings
        .as_ref()
        .and_then(|settings| settings.ports.as_ref())
        .map(|ports| {
            ports
                .iter()
                .filter_map(|(key, bindings)| {
                    // Key format is "<port>/<protocol>".
                    let (container_port, protocol) = key.split_once('/')?;
                    let container_port = container_port.parse().ok()?;
                    Some(
                        bindings
                            .clone()
                            .unwrap_or_default()
                            .into_iter()
                            .map(move |binding| ContainerPort {
                                host_ip: binding.host_ip,
                                host_port: binding.host_port,
                                container_port,
                                protocol: protocol.to_string(),
                            }),
                    )
                })
                .flatten()
                .collect()
        })
        .unwrap_or_default();
    let networks = response
        .network_settings
        .as_ref()
        .and_then(|settings| settings.networks.as_ref())
        .map(|networks| {
            networks
                .iter()
                .map(|(name, endpoint)| ContainerNetwork {
                    name: name.clone(),
                    ip: endpoint.ip_address.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ContainerDetails {
        mounts,
        ports,
        networks,
        main_ip: None,
    })
}

async fn inspect_kube_pod(
    context: Option<&str>,
    namespace: &str,
    pod_name: &str,
    pod_container: Option<&str>,
) -> Result<ContainerDetails, ContainerError> {
    let (client, _) = crate::engine::kube_client_for(context).await?;
    let pods: kube::Api<Pod> = kube::Api::namespaced(client, namespace);
    let pod = pods
        .get(pod_name)
        .await
        .map_err(|error| ContainerError::Engine(error.to_string()))?;
    let spec = pod.spec.as_ref();
    let volumes: std::collections::HashSet<_> = spec
        .and_then(|spec| spec.volumes.as_deref())
        .unwrap_or_default()
        .iter()
        .map(|volume| volume.name.as_str())
        .collect();
    // Merge specs only when no container is pinned; a pinned pod describes
    // that container so sidecar mounts and ports stay out of the details. A
    // pin that names no container is stale (renamed or removed since the
    // profile was written), so the whole pod is described instead of nothing.
    let pinned = pod_container.is_some_and(|name| {
        spec.is_some_and(|spec| {
            spec.containers
                .iter()
                .any(|container| container.name == name)
        })
    });
    let in_scope = |container: &&k8s_openapi::api::core::v1::Container| {
        !pinned || pod_container == Some(container.name.as_str())
    };
    // Several containers may mount the same volume (the auto-injected
    // kube-api-access volume sits in every container), so the merged view
    // keeps each distinct mapping once.
    let mut mounts = Vec::new();
    let mut ports = Vec::new();
    let mut seen_mounts = std::collections::HashSet::new();
    let mut seen_ports = std::collections::HashSet::new();
    for container in spec
        .iter()
        .flat_map(|spec| spec.containers.iter())
        .filter(in_scope)
    {
        for mount in container.volume_mounts.as_deref().unwrap_or_default() {
            if volumes.contains(mount.name.as_str())
                && seen_mounts.insert((&mount.name, &mount.mount_path))
            {
                mounts.push(ContainerMount {
                    source: mount.name.clone(),
                    destination: mount.mount_path.clone(),
                });
            }
        }
        for port in container.ports.as_deref().unwrap_or_default() {
            let Ok(container_port) = u16::try_from(port.container_port) else {
                continue;
            };
            let protocol = port.protocol.as_deref().unwrap_or("TCP");
            if seen_ports.insert((
                port.host_ip.as_deref(),
                port.host_port,
                container_port,
                protocol,
            )) {
                ports.push(ContainerPort {
                    host_ip: port.host_ip.clone(),
                    host_port: port.host_port.map(|port| port.to_string()),
                    container_port,
                    protocol: protocol.to_owned(),
                });
            }
        }
    }
    let main_ip = pod
        .status
        .as_ref()
        .and_then(|status| status.pod_ip.clone())
        .filter(|ip| !ip.is_empty());
    Ok(ContainerDetails {
        mounts,
        ports,
        networks: Vec::new(),
        main_ip,
    })
}
