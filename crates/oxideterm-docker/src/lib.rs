// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Container runtime access for local Docker-compatible engines and Kubernetes pods.
//!
//! Owns engine discovery, container/pod access, and the transports returned
//! to terminal and port-forwarding consumers.

pub mod engine;
pub mod exec;
pub mod files;
pub mod list;
pub mod port_forward;
pub mod types;

pub use engine::{discover_engines, discover_kube_engines};
pub use exec::{ContainerExecTransport, DEFAULT_SHELL_CANDIDATES, open_container_exec};
pub use files::{
    ContainerFileEntry, ContainerFileKind, ContainerFileListing, delete_container_path,
    download_container_path_to_local, list_container_dir, mkdir_container_dir, read_container_file,
    rename_container_path, upload_local_path_to_container, write_container_file,
};
pub use list::{inspect_container, list_containers, list_kube_namespaces, start_container};
pub use port_forward::{KubePortForwardHandle, KubePortForwardSpec, start_kube_port_forward};
pub use types::{
    ContainerConnectionConfig, ContainerDetails, ContainerEntry, ContainerError,
    ContainerLaunchMode, ContainerMount, ContainerNetwork, ContainerPort, DEFAULT_KUBE_DEBUG_IMAGE,
    EngineInfo, EngineKind, EngineTarget, KUBE_ALL_NAMESPACES, PodContainerInfo,
};
