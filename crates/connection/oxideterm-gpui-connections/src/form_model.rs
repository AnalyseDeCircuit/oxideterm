//! Values consumed by the shared form, independent of a transport runtime.
pub const TERMINAL_TYPE_PRESETS: &[&str] = &[
    "xterm-256color",
    "xterm-direct",
    "xterm",
    "tmux-256color",
    "vt420",
    "vt320",
    "vt220",
    "vt102",
    "vt100",
    "vt52",
    "linux",
    "ansi",
    "oxideterm",
];

#[cfg(not(target_family = "wasm"))]
pub use oxideterm_connections::{
    ET_DEFAULT_PORT_TEXT, ET_SSH_DEFAULT_PORT_TEXT as ET_DEFAULT_SSH_PORT_TEXT, EtIpFamily,
    FtpPassiveMode,
};
#[cfg(not(target_family = "wasm"))]
pub(crate) use oxideterm_et::DEFAULT_ETTERMINAL_EXECUTABLE as ET_DEFAULT_SERVER_EXECUTABLE;
#[cfg(target_family = "wasm")]
pub(crate) const ET_DEFAULT_SERVER_EXECUTABLE: &str = "etterminal";
#[cfg(target_family = "wasm")]
#[path = "form_state/choices.rs"]
mod choices;
#[cfg(target_family = "wasm")]
pub use choices::*;
#[cfg(not(target_family = "wasm"))]
pub use oxideterm_connections::{
    AuthType, ConnectionInfo, ConnectionSftpOnConnectPolicy, ConnectionSshTools,
    ConnectionTerminalBackspaceSequence, ConnectionTerminalBellPolicy,
    ConnectionTerminalDeleteSequence, ConnectionTerminalEmulationMode, ConnectionTerminalEncoding,
    ConnectionTerminalOptions, ConnectionTerminalSessionLogPolicy, ConnectionTransport,
    ConnectionX11ForwardingMode, ConnectionX11ForwardingOptions,
    DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS, DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX,
    DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS, DEFAULT_TERMINAL_TYPE, ManagedSshKeyInfo,
    MoshIpFamily, MoshPredictionMode, MoshUdpPortSelection, RDP_DEFAULT_PORT_TEXT,
    SSH_DEFAULT_PORT_TEXT, SavedUpstreamProxyProtocol, SerialDisplayMode, SerialLineEnding,
    SerialSendMode, SshAlgorithmPreferences, SshChannelStrategy, StandaloneSftpTransferMode,
    TELNET_DEFAULT_PORT_TEXT, TransportUsernameTransition, VNC_DEFAULT_PORT_TEXT,
    is_valid_terminal_type, transport_is_persistable, transport_port_replacement,
    transport_username_transition,
};
#[cfg(not(target_family = "wasm"))]
pub use oxideterm_ssh::{
    MacOsXQuartzState, MacOsXQuartzStatus, NodeId, SshAlgorithmCategory, WindowsX11RuntimeSource,
    WindowsX11State, WindowsX11Status, XQUARTZ_DOWNLOAD_URL, XQUARTZ_HOMEBREW_COMMAND,
};
#[cfg(target_family = "wasm")]
pub const XQUARTZ_DOWNLOAD_URL: &str = "https://www.xquartz.org/";
#[cfg(target_family = "wasm")]
pub const XQUARTZ_HOMEBREW_COMMAND: &str = "brew install --cask xquartz";
#[cfg(target_family = "wasm")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MacOsXQuartzState {
    NotInstalled,
    InstalledNotRunning,
    Ready,
}
#[cfg(target_family = "wasm")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MacOsXQuartzStatus {
    pub state: MacOsXQuartzState,
    pub homebrew_available: bool,
}
#[cfg(target_family = "wasm")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowsX11RuntimeSource {
    ExternalDisplay,
    ManagedPlugin,
    ExternalLocalZero,
    SystemVcXsrv,
    SystemXming,
}
#[cfg(target_family = "wasm")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowsX11State {
    NotInstalled,
    PluginNeedsAttention,
    Ready(WindowsX11RuntimeSource),
}
#[cfg(target_family = "wasm")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowsX11Status {
    pub state: WindowsX11State,
    pub plugin_installed: bool,
    pub plugin_approved: bool,
}
#[cfg(not(target_family = "wasm"))]
pub use oxideterm_terminal::{SerialFlowControl, SerialParity, SerialPortInfo, ShellInfo};
