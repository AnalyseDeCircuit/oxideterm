mod batch;
mod connection_import;
mod connection_transport;
mod draft;
mod identity;
pub use identity::{HopIdentities, SshIdentities, SshImportPolicy};
mod keychain;
pub mod oxide_file;
pub mod pinyin;
mod secret;
mod ssh_config;
mod ssh_config_export;
mod ssh_config_sync;
mod ssh_keys;
mod ssh_paths;
mod store;
pub use store::{
    LoginActions, LoginProfileKind, LoginStep, SavedSshIdentity, SshLoginCredential,
    SshLoginEndpoint,
};
pub mod totp;
pub use batch::{
    BatchAddResult, BatchDataParse, BatchDataRow, BatchDuplicateNamePolicy,
    BatchExistingConnection, BatchIssue, BatchIssueKind, BatchPreview, BatchPreviewRow,
    BatchRowAuth, BatchRowStatus, BatchTemplate, MAX_BATCH_ROWS, ResolvedBatchRow, apply_batch,
    normalize_batch_tags, parse_batch_data, parse_batch_template, resolve_batch_rows,
};
pub use connection_import::ai_import::*;
pub use connection_import::{
    ConnectionImportApplyRequest, ConnectionImportApplyResult, ConnectionImportDuplicateStrategy,
    ConnectionImportError, ConnectionImportErrorInfo, ConnectionImportPreview,
    ConnectionImportSource, ImportedConnectionAuthType, ImportedConnectionDraft,
    ImportedConnectionProtocol, ImportedProxyHopDraft, StagedImportPasswords,
    apply_connection_import, apply_imported_drafts, preview_connection_import,
    preview_connection_import_with_password, refresh_preview_duplicates,
};
pub use connection_transport::{
    ConnectionTransport, ET_DEFAULT_PORT, ET_DEFAULT_PORT_TEXT, ET_SSH_DEFAULT_PORT_TEXT,
    MOSH_DEFAULT_PORT_TEXT, RDP_DEFAULT_PORT_TEXT, SSH_DEFAULT_PORT_TEXT, TELNET_DEFAULT_PORT_TEXT,
    TransportUsernameTransition, VNC_DEFAULT_PORT_TEXT, transport_default_port,
    transport_is_persistable, transport_port_replacement, transport_username_transition,
};
pub use draft::{
    ConnectionAuthDraft, ConnectionAuthDraftKind, ConnectionDraft, IMPORTED_GROUP, ProxyHopDraft,
    SSH_CONFIG_TAG, SSH_PROXY_COMMAND_TAG, SSH_REMOTE_COMMAND_TAG,
    first_available_default_key_path, save_request_from_draft, saved_auth_from_draft,
    saved_connection_from_ssh_host, saved_connection_from_ssh_host_with_policy,
};
pub use pinyin::{
    PINYIN_FULL_DELIMITER, PINYIN_INITIALS_DELIMITER, PinyinSearchIndex,
    append_pinyin_search_channels, matches_search_fields,
};
pub use secret::SecretString;
pub use ssh_config::{
    SshBatchImportResult, SshConfigHost, SshConfigImportError, SshConfigListing, SshConfigProxyHop,
    canonical_ssh_config_alias, default_ssh_config_path, import_ssh_config_alias,
    import_ssh_config_alias_with_policy, import_ssh_config_hosts,
    is_literal_ssh_config_alias_query, list_ssh_config_hosts, list_ssh_config_hosts_from_path,
    resolve_proxy_command, resolve_ssh_config_alias,
};
pub use ssh_config_export::{
    DEFAULT_SSH_CONFIG_EXPORT_FILENAME, SshConfigExport, SshConfigExportSummary,
    export_connections_to_ssh_config, write_connections_to_ssh_config_file,
};
pub use ssh_config_sync::{
    SshConfigSyncOutcome, SshConfigSyncService, sync_ssh_config_path_into_store,
};
pub use ssh_keys::{SshKeyInfo, list_available_ssh_keys};
pub use store::{
    ApplySavedConnectionsSyncOutcome, ApplySavedConnectionsSyncSnapshotResult, AuthType,
    BLE_ATT_MTU_MAX, BLE_ATT_MTU_MIN, BleProfile, BleProfilesSyncSnapshot,
    CLEARED_PROFILE_CREDENTIAL_KIND, CONFIG_VERSION, ConnectionCredentialSlot, ConnectionInfo,
    ConnectionOptions, ConnectionSftpOnConnectPolicy, ConnectionSshTools, ConnectionStore,
    ConnectionStoreCheckpoint, ConnectionStoreData, ConnectionTerminalBackspaceSequence,
    ConnectionTerminalBellPolicy, ConnectionTerminalDeleteSequence,
    ConnectionTerminalEmulationMode, ConnectionTerminalEncoding, ConnectionTerminalOptions,
    ConnectionTerminalSessionLogPolicy, ConnectionX11ForwardingMode,
    ConnectionX11ForwardingOptions, ContainerProfile, ContainerProfilesSyncSnapshot,
    CredentialOwner, CredentialSlot, CredentialSyncSelection, CredentialTarget,
    DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS, DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX,
    DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS, DEFAULT_TERMINAL_TYPE,
    DEFAULT_X11_UNTRUSTED_TIMEOUT_SECONDS, DeletedConnectionTombstone, EtIpFamily,
    EtProfilesSyncSnapshot, FtpPassiveMode, FtpProfile, FtpProfilesSyncSnapshot, FtpSecurity,
    GLOBAL_UPSTREAM_PROXY_PASSWORD_KEYCHAIN_ID, GenerateManagedSshKeyRequest,
    GeneratedSshKeyMaterial, LOCAL_SHELL_PRIVILEGE_CONNECTION_ID, LocalSyncMetadata,
    LocalTerminalProfile, ManagedSshKeyInfo, ManagedSshKeyOrigin, ManagedSshKeySyncRecord,
    ManagedSshKeyUsage, MoshIpFamily, MoshPredictionMode, MoshProfile, MoshProfilesSyncSnapshot,
    MoshUdpPortSelection, PROFILE_CREDENTIAL_KIND, PluginConnectionProfile,
    PreparedProfileCredentials, PreparedSavedConnectionsSync, PrivilegeCredentialSyncRecord,
    PrivilegePromptType, PrivilegeResponseMode, ProfileCredentialRestoreSummary, ProxyHopInfo,
    RemoteDesktopProfile, RemoteDesktopProfilesSyncSnapshot, ResolvedConnectionConfiguration,
    SaveBleProfileRequest, SaveConnectionRequest, SaveConnectionWithSftpPolicy,
    SaveContainerProfileRequest, SaveFtpProfileRequest, SaveLocalTerminalProfileRequest,
    SaveMoshProfileRequest, SavePrivilegeCredentialRequest, SaveRemoteDesktopProfileRequest,
    SaveSerialProfileRequest, SaveSqliteProfileRequest, SaveStandaloneSftpProfileRequest,
    SaveTelnetProfileRequest, SavedAuth, SavedConnection, SavedConnectionRuntimeSecrets,
    SavedConnectionSyncRecord, SavedConnectionsConflictStrategy, SavedConnectionsSyncCleanup,
    SavedConnectionsSyncSnapshot, SavedMoshProfileRuntimeSecrets, SavedPrivilegeCredential,
    SavedProxyCommand, SavedProxyHop, SavedStandaloneSftpEndpointRuntimeSecrets,
    SavedStandaloneSftpProfileRuntimeSecrets, SavedUpstreamProxyAuth, SavedUpstreamProxyConfig,
    SavedUpstreamProxyPolicy, SavedUpstreamProxyProtocol, SerialDisplayMode, SerialFlowControl,
    SerialLineEnding, SerialParity, SerialProfile, SerialProfilesSyncSnapshot, SerialSendMode,
    SqliteProfile, SshAlgorithmPreferences, SshChannelStrategy, SshKeyGenerationAlgorithm,
    StandaloneSftpEndpoint, StandaloneSftpProfile, StandaloneSftpProfilesSyncSnapshot,
    StandaloneSftpTransferMode, TelnetProfile, TelnetProfilesSyncSnapshot,
    default_telnet_upstream_proxy, format_local_terminal_args, generate_openssh_keypair,
    is_profile_credential, is_valid_terminal_type, normalize_terminal_type,
    parse_local_terminal_args, privilege_host_pattern_matches, privilege_host_scope_matches,
    validate_group_name,
};
pub use store::{
    LaunchProfile, ProfileEdit, ProfileKind, SshToolPreferences, UsageKind, UsageWriter,
};
pub use store::{SSH_COMMON_PRIVILEGE_SCOPE_ID, TotpBinding, TotpResolver};
pub use store::{
    SaveEtProfileRequest, SavedEtJumphost, SavedEtProfile, SavedEtProfileRuntimeSecrets,
    SavedEtTunnel, SavedEtTunnelEndpoint,
};
