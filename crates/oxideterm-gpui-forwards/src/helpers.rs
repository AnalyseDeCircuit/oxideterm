use super::{
    DetectedPort, FORWARDS_ALPHA_TRANSPARENT, FORWARDS_BG_ACTIVE_BORDER_ALPHA,
    FORWARDS_BG_ACTIVE_BORDER_HALF_ALPHA, FORWARDS_BG_ACTIVE_HOVER_ALPHA,
    FORWARDS_BG_ACTIVE_SUNKEN_ALPHA, FORWARDS_BG_ACTIVE_THEME_ALPHA, FORWARDS_TW_ALPHA_50,
    ForwardRule, ForwardStatus, ForwardType, I18n, TW_BLACK, color_for_background,
    color_for_background_or_alpha, color_with_alpha, rgb, tauri_glass_surface_shadow,
};

#[derive(Clone, Copy)]
pub(super) enum ForwardButtonVariant {
    Primary,
    Secondary,
    Ghost,
}

#[derive(Clone, Copy)]
pub(super) enum ForwardRowCorners {
    None,
    Top,
    Bottom,
}

pub(super) fn parse_port(value: &str) -> Option<u16> {
    let trimmed = value.trim();
    if trimmed.is_empty() || !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u16>().ok().filter(|port| *port > 0)
}

fn forwards_theme_bg(color: u32, has_background: bool) -> gpui::Rgba {
    color_for_background(color, has_background, FORWARDS_BG_ACTIVE_THEME_ALPHA)
}

pub(super) fn forwards_theme_panel_bg(color: u32, has_background: bool) -> gpui::Rgba {
    forwards_theme_bg(color, has_background)
}

pub(super) fn forwards_theme_card_bg(color: u32, has_background: bool) -> gpui::Rgba {
    forwards_theme_bg(color, has_background)
}

pub(super) fn forwards_theme_card_surface(surface: gpui::Div, color: u32) -> gpui::Div {
    // Forwards tables use Tauri bg-theme-bg-card, so keep the shared
    // --theme-card-shadow separate from the per-page background alpha helper.
    tauri_glass_surface_shadow(surface, color)
}

pub(super) fn forwards_theme_sunken_bg(color: u32, has_background: bool) -> gpui::Rgba {
    color_for_background(color, has_background, FORWARDS_BG_ACTIVE_SUNKEN_ALPHA)
}

pub(super) fn forwards_theme_hover_bg(color: u32, has_background: bool) -> gpui::Rgba {
    color_for_background(color, has_background, FORWARDS_BG_ACTIVE_HOVER_ALPHA)
}

pub(super) fn forwards_theme_border(color: u32, has_background: bool) -> gpui::Rgba {
    color_for_background(color, has_background, FORWARDS_BG_ACTIVE_BORDER_ALPHA)
}

pub(super) fn forwards_theme_border_half(color: u32, has_background: bool) -> gpui::Rgba {
    color_for_background_or_alpha(
        color,
        has_background,
        FORWARDS_BG_ACTIVE_BORDER_HALF_ALPHA,
        FORWARDS_TW_ALPHA_50,
    )
}

pub(super) fn forwards_theme_with_alpha(color: u32, alpha: u32) -> gpui::Rgba {
    color_with_alpha(color, alpha)
}

pub(super) fn forwards_palette_color(color: u32) -> gpui::Rgba {
    rgb(color)
}

pub(super) fn forwards_palette_alpha(color: u32, alpha: u32) -> gpui::Rgba {
    color_with_alpha(color, alpha)
}

pub(super) fn forwards_text_has_cjk(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch as u32,
            0x3400..=0x4dbf
                | 0x4e00..=0x9fff
                | 0xf900..=0xfaff
                | 0x20000..=0x2a6df
                | 0x2a700..=0x2b73f
                | 0x2b740..=0x2b81f
                | 0x2b820..=0x2ceaf
                | 0x30000..=0x3134f
        )
    })
}

pub(super) fn forwards_transparent() -> gpui::Rgba {
    forwards_palette_alpha(TW_BLACK, FORWARDS_ALPHA_TRANSPARENT)
}

pub(super) fn forward_addresses(rule: &ForwardRule) -> (String, String) {
    let (local, remote) = match rule.forward_type {
        ForwardType::Remote => (
            format!("{}:{}", rule.target_host, rule.target_port),
            format!("{}:{}", rule.bind_address, rule.bind_port),
        ),
        ForwardType::Local | ForwardType::Dynamic => (
            format!("{}:{}", rule.bind_address, rule.bind_port),
            format!("{}:{}", rule.target_host, rule.target_port),
        ),
    };
    if oxideterm_gpui_ui::privacy_mode_enabled() {
        (
            oxideterm_gpui_ui::mask_endpoint(&local),
            oxideterm_gpui_ui::mask_endpoint(&remote),
        )
    } else {
        (local, remote)
    }
}

pub(super) fn forward_type_key(forward_type: ForwardType, i18n: &I18n) -> String {
    match forward_type {
        ForwardType::Local => i18n.t("forwards.type.local"),
        ForwardType::Remote => i18n.t("forwards.type.remote"),
        ForwardType::Dynamic => i18n.t("forwards.type.dynamic"),
    }
}

pub(super) fn forward_type_label(rule: ForwardRule, i18n: &I18n) -> String {
    forward_type_key(rule.forward_type, i18n)
}

pub(super) fn forward_status_key(status: &ForwardStatus) -> &'static str {
    match status {
        ForwardStatus::Starting => "forwards.status.starting",
        ForwardStatus::Active => "forwards.status.active",
        ForwardStatus::Stopped => "forwards.status.stopped",
        ForwardStatus::Error => "forwards.status.error",
        ForwardStatus::Suspended => "forwards.status.suspended",
    }
}

pub(super) fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    let units = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut index = 0;
    while value >= 1024.0 && index + 1 < units.len() {
        value /= 1024.0;
        index += 1;
    }
    format!("{value:.1} {}", units[index])
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum RemotePortOwnership {
    /// Listener created on the remote host by an active/starting Remote Forward (-R)
    /// owned by this client.
    MyRemoteForward,
    /// Non-22 listener owned by an SSH daemon process that does not match any of this
    /// client's Remote Forwards (typically another client's SSH -R tunnel).
    OtherSshTunnel,
    /// Ordinary remote service, or an unattributed listener whose process name is
    /// unavailable (e.g. non-root `ss`/`netstat` output).
    Service,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum RemotePortFilter {
    #[default]
    All,
    Mine,
    OtherSsh,
    Services,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ClassifiedRemotePort {
    pub(super) port: DetectedPort,
    pub(super) ownership: RemotePortOwnership,
    pub(super) locally_forwarded: bool,
}

impl ClassifiedRemotePort {
    pub(super) fn is_mine(&self) -> bool {
        self.ownership == RemotePortOwnership::MyRemoteForward || self.locally_forwarded
    }

    pub(super) fn matches_filter(&self, filter: RemotePortFilter) -> bool {
        match filter {
            RemotePortFilter::All => true,
            RemotePortFilter::Mine => self.is_mine(),
            RemotePortFilter::OtherSsh => self.ownership == RemotePortOwnership::OtherSshTunnel,
            RemotePortFilter::Services => self.ownership == RemotePortOwnership::Service,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BindScope<'a> {
    Any,
    Loopback,
    Specific(&'a str),
}

fn normalize_bind_scope(addr: &str) -> BindScope<'_> {
    let trimmed = addr.trim();
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    let host = unbracketed.split('%').next().unwrap_or(unbracketed);
    if host.is_empty()
        || host == "*"
        || host == "0.0.0.0"
        || host == "::"
        || host == "::0"
        || host.eq_ignore_ascii_case("::ffff:0.0.0.0")
    {
        BindScope::Any
    } else if host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || host == "::1"
        || host.eq_ignore_ascii_case("::ffff:127.0.0.1")
    {
        BindScope::Loopback
    } else {
        BindScope::Specific(host)
    }
}

fn remote_bind_matches(rule_bind: &str, detected_bind: &str) -> bool {
    match (
        normalize_bind_scope(rule_bind),
        normalize_bind_scope(detected_bind),
    ) {
        // GatewayPorts=no may downgrade a wildcard -R bind to loopback, and
        // GatewayPorts=yes may promote a loopback -R bind to wildcard.
        (BindScope::Any | BindScope::Loopback, BindScope::Any | BindScope::Loopback) => true,
        (BindScope::Specific(a), BindScope::Specific(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

fn local_target_matches(rule_target: &str, detected_bind: &str) -> bool {
    match (
        normalize_bind_scope(rule_target),
        normalize_bind_scope(detected_bind),
    ) {
        (BindScope::Loopback | BindScope::Any, BindScope::Loopback | BindScope::Any) => true,
        (BindScope::Specific(a), BindScope::Specific(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

/// Best-effort check for SSH server daemons that open remote `-R` listeners.
/// Excludes SSH client binaries (`ssh`, `ssh-agent`, `autossh`) to avoid false alerts.
pub(super) fn is_ssh_daemon_process(process_name: &str) -> bool {
    let trimmed = process_name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let basename = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let token = basename.split([':', ' ', '\t']).next().unwrap_or(basename);
    token.eq_ignore_ascii_case("sshd")
        || token.eq_ignore_ascii_case("sshd.exe")
        || token.eq_ignore_ascii_case("sshd-session")
        || token.eq_ignore_ascii_case("sshd-net")
        || token.eq_ignore_ascii_case("dropbear")
        || token.eq_ignore_ascii_case("dropbearmulti")
        || token
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("sshd-"))
}

pub(super) fn classify_remote_ports(
    detected_ports: &[DetectedPort],
    forwards: &[ForwardRule],
) -> Vec<ClassifiedRemotePort> {
    let mut classified: Vec<ClassifiedRemotePort> = detected_ports
        .iter()
        .filter(|port| port.port != 22)
        .map(|port| {
            let is_ssh_daemon = port
                .process_name
                .as_deref()
                .is_some_and(is_ssh_daemon_process);
            // A Remote Forward (-R) listener is opened by the remote SSH daemon
            // (or unattributed when non-root hides process names); never claim an
            // unrelated service like `nginx` on the same port as our SSH tunnel.
            let matches_my_remote = port.process_name.is_none() || is_ssh_daemon;
            let is_my_remote = matches_my_remote
                && forwards.iter().any(|rule| {
                    rule.forward_type == ForwardType::Remote
                        && matches!(rule.status, ForwardStatus::Active | ForwardStatus::Starting)
                        && rule.bind_port == port.port
                        && remote_bind_matches(&rule.bind_address, &port.bind_addr)
                });
            let ownership = if is_my_remote {
                RemotePortOwnership::MyRemoteForward
            } else if is_ssh_daemon {
                RemotePortOwnership::OtherSshTunnel
            } else {
                RemotePortOwnership::Service
            };
            let locally_forwarded = !is_my_remote
                && forwards.iter().any(|rule| {
                    rule.forward_type == ForwardType::Local
                        && matches!(rule.status, ForwardStatus::Active | ForwardStatus::Starting)
                        && rule.target_port == port.port
                        && local_target_matches(&rule.target_host, &port.bind_addr)
                });
            ClassifiedRemotePort {
                port: port.clone(),
                ownership,
                locally_forwarded,
            }
        })
        .collect();
    classified.sort_by(|a, b| {
        a.ownership
            .cmp(&b.ownership)
            .then_with(|| a.port.port.cmp(&b.port.port))
            .then_with(|| a.port.bind_addr.cmp(&b.port.bind_addr))
    });
    classified
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detected(port: u16, bind_addr: &str, process_name: Option<&str>) -> DetectedPort {
        DetectedPort {
            port,
            bind_addr: bind_addr.to_string(),
            process_name: process_name.map(str::to_string),
            pid: process_name.map(|_| 1234),
        }
    }

    #[test]
    fn ssh_daemon_matcher_distinguishes_daemons_from_clients_and_services() {
        for daemon in [
            "sshd",
            "/usr/sbin/sshd",
            "sshd-session",
            "sshd-net",
            "sshd: alice [priv]",
            "sshd.exe",
            "dropbear",
        ] {
            assert!(
                is_ssh_daemon_process(daemon),
                "expected `{daemon}` to be recognized as an SSH daemon"
            );
        }
        for non_daemon in [
            "",
            "ssh",
            "ssh-agent",
            "autossh",
            "nginx",
            "postgres",
            "node",
        ] {
            assert!(
                !is_ssh_daemon_process(non_daemon),
                "expected `{non_daemon}` not to be classified as an SSH daemon"
            );
        }
    }

    #[test]
    fn classify_remote_ports_separates_my_tunnels_other_ssh_and_services_with_address_rules() {
        let mut my_remote_active = ForwardRule::remote("0.0.0.0", 9000, "localhost", 3000);
        my_remote_active.status = ForwardStatus::Active;

        let mut my_remote_stopped = ForwardRule::remote("localhost", 9001, "localhost", 3001);
        my_remote_stopped.status = ForwardStatus::Stopped;

        let mut my_local_loopback = ForwardRule::local("127.0.0.1", 15432, "localhost", 5432);
        my_local_loopback.status = ForwardStatus::Active;

        let mut my_local_remote_host = ForwardRule::local("127.0.0.1", 16379, "10.0.0.9", 6379);
        my_local_remote_host.status = ForwardStatus::Active;

        let forwards = vec![
            my_remote_active,
            my_remote_stopped,
            my_local_loopback,
            my_local_remote_host,
        ];

        let ports = vec![
            // Port 22 is always excluded.
            detected(22, "0.0.0.0", Some("sshd")),
            // Ordinary service forwarded locally via localhost -> Service + locally_forwarded.
            detected(5432, "127.0.0.1", Some("postgres")),
            // Local listener on 127.0.0.1:6379 must NOT match a Local Forward targeting 10.0.0.9:6379.
            detected(6379, "127.0.0.1", Some("redis-server")),
            // Another user's remote forward on non-22 port (OpenSSH 9.8+ sshd-session).
            detected(8443, "127.0.0.1", Some("sshd-session")),
            // Stopped Remote Forward rule must not claim an active sshd listener as ours.
            detected(9001, "127.0.0.1", Some("sshd")),
            // Our active wildcard -R downgraded to loopback by GatewayPorts=no.
            detected(9000, "::1", Some("sshd")),
            // Unrelated nginx on same port as our -R on a specific different interface must stay Service.
            detected(9000, "10.0.0.5", Some("nginx")),
            // Non-root scan with missing process name must stay Service, not false-alarm OtherSsh.
            detected(8080, "0.0.0.0", None),
        ];

        let classified = classify_remote_ports(&ports, &forwards);
        let summary: Vec<(u16, &str, RemotePortOwnership, bool)> = classified
            .iter()
            .map(|c| {
                (
                    c.port.port,
                    c.port.bind_addr.as_str(),
                    c.ownership,
                    c.locally_forwarded,
                )
            })
            .collect();

        assert_eq!(
            summary,
            vec![
                (9000, "::1", RemotePortOwnership::MyRemoteForward, false),
                (
                    8443,
                    "127.0.0.1",
                    RemotePortOwnership::OtherSshTunnel,
                    false
                ),
                (
                    9001,
                    "127.0.0.1",
                    RemotePortOwnership::OtherSshTunnel,
                    false
                ),
                (5432, "127.0.0.1", RemotePortOwnership::Service, true),
                (6379, "127.0.0.1", RemotePortOwnership::Service, false),
                (8080, "0.0.0.0", RemotePortOwnership::Service, false),
                (9000, "10.0.0.5", RemotePortOwnership::Service, false),
            ]
        );

        let mine_ports: Vec<u16> = classified
            .iter()
            .filter(|c| c.matches_filter(RemotePortFilter::Mine))
            .map(|c| c.port.port)
            .collect();
        assert_eq!(mine_ports, vec![9000, 5432]);

        let other_ssh_ports: Vec<u16> = classified
            .iter()
            .filter(|c| c.matches_filter(RemotePortFilter::OtherSsh))
            .map(|c| c.port.port)
            .collect();
        assert_eq!(other_ssh_ports, vec![8443, 9001]);
    }
}
