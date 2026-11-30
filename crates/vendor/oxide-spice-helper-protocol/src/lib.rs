//! Versioned, bounded IPC shared by the OxideSpice helper and its host process.

mod handshake;
mod proxmox;
#[cfg(unix)]
pub mod scanout;
mod usb_filter;
mod vv;
pub use proxmox::ProxmoxConfigError;
pub use usb_filter::UsbFilter;
pub use vv::ViewerFile;
mod wire;

pub use handshake::{
    FULL_HELPER_CAPABILITIES, HELPER_IPC_PROTOCOL_VERSION, HelperBuildInfo, HelperCapability,
    HelperHandshakeRejection, HelperHello, HelperHelloAck, HelperHelloAckError, HelperMetadata,
    ServerHandshake, WireEncoding,
};
pub use wire::*;
