// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::net::SocketAddr;
use std::sync::Arc;

use k8s_openapi::api::core::v1::Pod;
use kube::Api;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::types::ContainerError;

const MAX_CONNECTIONS: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KubePortForwardSpec {
    pub context: Option<String>,
    pub namespace: String,
    pub pod_name: String,
    pub local_bind: String,
    pub local_port: u16,
    pub remote_port: u16,
}

pub struct KubePortForwardHandle {
    local_addr: SocketAddr,
    spec: KubePortForwardSpec,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl KubePortForwardHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn spec(&self) -> &KubePortForwardSpec {
        &self.spec
    }

    pub fn is_running(&self) -> bool {
        !self.cancel.is_cancelled() && !self.task.is_finished()
    }

    pub fn stop(&self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

impl Drop for KubePortForwardHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn normalize_port_forward_spec(
    mut spec: KubePortForwardSpec,
) -> Result<KubePortForwardSpec, ContainerError> {
    if spec.remote_port == 0 {
        return Err(ContainerError::Exec("Remote port must be nonzero".into()));
    }
    spec.pod_name = spec.pod_name.trim().into();
    if spec.pod_name.is_empty() {
        return Err(ContainerError::Exec("Pod name is required".into()));
    }
    spec.namespace = match spec.namespace.trim() {
        "" => "default",
        namespace => namespace,
    }
    .into();
    spec.local_bind = match spec.local_bind.trim() {
        "" => "127.0.0.1",
        bind => bind,
    }
    .into();
    Ok(spec)
}

pub async fn start_kube_port_forward(
    spec: KubePortForwardSpec,
) -> Result<KubePortForwardHandle, ContainerError> {
    let spec = normalize_port_forward_spec(spec)?;
    let (client, _) = crate::engine::kube_client_for(spec.context.as_deref()).await?;
    let pods = Api::<Pod>::namespaced(client, &spec.namespace);
    pods.get(&spec.pod_name)
        .await
        .map_err(|error| ContainerError::Exec(error.to_string()))?;
    let listener = TcpListener::bind((spec.local_bind.as_str(), spec.local_port))
        .await
        .map_err(|error| ContainerError::Exec(format!("Cannot bind port forward: {error}")))?;
    let local_addr = listener
        .local_addr()
        .map_err(|error| ContainerError::Exec(error.to_string()))?;

    let cancel = CancellationToken::new();
    let listener_cancel = cancel.clone();
    let pod_name = spec.pod_name.clone();
    let remote_port = spec.remote_port;
    let task = tokio::spawn(async move {
        // A listener failure must also close connections that it already accepted.
        let _on_exit = listener_cancel.clone().drop_guard();
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        listener_cancel
            .run_until_cancelled(async {
                loop {
                    let Ok(permit) = slots.clone().acquire_owned().await else {
                        break;
                    };
                    let Ok((tcp, _)) = listener.accept().await else {
                        break;
                    };
                    let pods = pods.clone();
                    let pod_name = pod_name.clone();
                    let conn_cancel = listener_cancel.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        forward_connection(tcp, &pods, &pod_name, remote_port, conn_cancel).await;
                    });
                }
            })
            .await;
    });
    Ok(KubePortForwardHandle {
        local_addr,
        spec,
        cancel,
        task,
    })
}

async fn forward_connection(
    mut tcp: TcpStream,
    pods: &Api<Pod>,
    pod_name: &str,
    remote_port: u16,
    conn_cancel: CancellationToken,
) {
    let Some(Ok(mut pf)) = conn_cancel
        .run_until_cancelled(pods.portforward(pod_name, &[remote_port]))
        .await
    else {
        return;
    };
    if let (Some(mut upstream), Some(port_error)) =
        (pf.take_stream(remote_port), pf.take_error(remote_port))
    {
        tokio::select! {
            _ = conn_cancel.cancelled() => {},
            Some(_) = port_error => {},
            _ = tokio::io::copy_bidirectional(&mut tcp, &mut upstream) => {},
        }
    }
    // Portforwarder owns a separate WebSocket task; dropping it would detach
    // that task if the peer never completes the closing handshake.
    pf.abort();
    let _ = pf.join().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_port_forward_spec_defaults_bind_and_namespace_and_requires_a_target() {
        let spec = KubePortForwardSpec {
            context: Some("staging".into()),
            namespace: " ".into(),
            pod_name: " api-1 ".into(),
            local_bind: "\t".into(),
            local_port: 0,
            remote_port: 8080,
        };
        assert_eq!(
            normalize_port_forward_spec(spec.clone()).unwrap(),
            KubePortForwardSpec {
                namespace: "default".into(),
                local_bind: "127.0.0.1".into(),
                pod_name: "api-1".into(),
                ..spec.clone()
            }
        );
        let explicit = normalize_port_forward_spec(KubePortForwardSpec {
            namespace: " apps ".into(),
            local_bind: " ::1 ".into(),
            ..spec.clone()
        })
        .unwrap();
        assert_eq!(
            (explicit.namespace.as_str(), explicit.local_bind.as_str()),
            ("apps", "::1")
        );
        let mut zero_port = spec.clone();
        zero_port.remote_port = 0;
        assert!(normalize_port_forward_spec(zero_port).is_err());
        let mut blank_pod = spec;
        blank_pod.pod_name = " ".into();
        assert!(normalize_port_forward_spec(blank_pod).is_err());
    }
}
