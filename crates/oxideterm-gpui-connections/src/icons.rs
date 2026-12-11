use gpui::{AnyElement, IntoElement, Rgba, Styled, StyledImage, img, px};
use oxideterm_gpui_ui::icons::LucideIcon;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionIcon {
    Lucide(LucideIcon),
    Distro(&'static DistroIcon),
}

impl From<LucideIcon> for SessionIcon {
    fn from(icon: LucideIcon) -> Self {
        Self::Lucide(icon)
    }
}

/// Dimming applied to distro brand artwork when its row is unlit. The image
/// renderer preserves brand colors, so the unlit state dims instead of
/// recoloring the way Lucide glyphs do.
pub const UNLIT_DISTRO_OPACITY: f32 = 0.35;

impl SessionIcon {
    pub fn render(self, size: f32, color: Rgba, lit: bool) -> AnyElement {
        match self {
            Self::Lucide(icon) => gpui::svg()
                .path(icon.path())
                .size(px(size))
                .text_color(color)
                .into_any_element(),
            // Use the color-preserving image renderer; a theme mask would alter the brand artwork.
            Self::Distro(icon) => img(icon.path)
                .size(px(size))
                .object_fit(gpui::ObjectFit::Contain)
                .opacity(if lit { 1.0 } else { UNLIT_DISTRO_OPACITY })
                .into_any_element(),
        }
    }
}

pub fn resolved_session_icon(manual: Option<&str>, system_name: Option<&str>) -> SessionIcon {
    if let Some(manual) = manual.map(str::trim).filter(|id| !id.is_empty()) {
        return session_icon_from_id(Some(manual)).unwrap_or(LucideIcon::Server.into());
    }
    // Match the distribution's name, not ID_LIKE or an incidental substring in a derivative name.
    let Some(system_name) = system_name else {
        return LucideIcon::Server.into();
    };
    DISTRO_ICONS
        .iter()
        .find(|icon| {
            let mut words = system_name.split_whitespace();
            if words
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case(icon.id))
            {
                return true;
            }
            let mut words = system_name.split_whitespace();
            icon.name.split_whitespace().all(|part| {
                words
                    .next()
                    .is_some_and(|word| word.eq_ignore_ascii_case(part))
            })
        })
        .map(SessionIcon::Distro)
        .unwrap_or(LucideIcon::Server.into())
}

#[derive(Clone, Copy)]
pub struct SessionIconChoice {
    pub id: &'static str,
    pub icon: LucideIcon,
}

// Persist stable string ids instead of enum names so stored connections can
// survive icon rendering changes and later brand-icon additions.
pub const SESSION_ICON_CHOICES: &[SessionIconChoice] = &[
    SessionIconChoice {
        id: "activity",
        icon: LucideIcon::Activity,
    },
    SessionIconChoice {
        id: "app-window",
        icon: LucideIcon::AppWindow,
    },
    SessionIconChoice {
        id: "arrow-left-right",
        icon: LucideIcon::ArrowLeftRight,
    },
    SessionIconChoice {
        id: "arrow-up-down",
        icon: LucideIcon::ArrowUpDown,
    },
    SessionIconChoice {
        id: "bluetooth",
        icon: LucideIcon::Bluetooth,
    },
    SessionIconChoice {
        id: "book-open",
        icon: LucideIcon::BookOpen,
    },
    SessionIconChoice {
        id: "bot",
        icon: LucideIcon::Bot,
    },
    SessionIconChoice {
        id: "brain",
        icon: LucideIcon::Brain,
    },
    SessionIconChoice {
        id: "cable",
        icon: LucideIcon::Cable,
    },
    SessionIconChoice {
        id: "check-circle",
        icon: LucideIcon::CheckCircle,
    },
    SessionIconChoice {
        id: "circle",
        icon: LucideIcon::Circle,
    },
    SessionIconChoice {
        id: "clock",
        icon: LucideIcon::Clock,
    },
    SessionIconChoice {
        id: "cloud",
        icon: LucideIcon::Cloud,
    },
    SessionIconChoice {
        id: "code",
        icon: LucideIcon::Code2,
    },
    SessionIconChoice {
        id: "cpu",
        icon: LucideIcon::Cpu,
    },
    SessionIconChoice {
        id: "download",
        icon: LucideIcon::Download,
    },
    SessionIconChoice {
        id: "file",
        icon: LucideIcon::File,
    },
    SessionIconChoice {
        id: "file-archive",
        icon: LucideIcon::FileArchive,
    },
    SessionIconChoice {
        id: "file-audio",
        icon: LucideIcon::FileAudio,
    },
    SessionIconChoice {
        id: "file-code",
        icon: LucideIcon::FileCode,
    },
    SessionIconChoice {
        id: "file-image",
        icon: LucideIcon::FileImage,
    },
    SessionIconChoice {
        id: "file-json",
        icon: LucideIcon::FileJson,
    },
    SessionIconChoice {
        id: "file-lock",
        icon: LucideIcon::FileLock,
    },
    SessionIconChoice {
        id: "file-play",
        icon: LucideIcon::FilePlay,
    },
    SessionIconChoice {
        id: "file-plus",
        icon: LucideIcon::FilePlus,
    },
    SessionIconChoice {
        id: "file-spreadsheet",
        icon: LucideIcon::FileSpreadsheet,
    },
    SessionIconChoice {
        id: "file-terminal",
        icon: LucideIcon::FileTerminal,
    },
    SessionIconChoice {
        id: "file-text",
        icon: LucideIcon::FileText,
    },
    SessionIconChoice {
        id: "file-video",
        icon: LucideIcon::FileVideo,
    },
    SessionIconChoice {
        id: "folder",
        icon: LucideIcon::Folder,
    },
    SessionIconChoice {
        id: "folder-archive",
        icon: LucideIcon::FolderArchive,
    },
    SessionIconChoice {
        id: "folder-input",
        icon: LucideIcon::FolderInput,
    },
    SessionIconChoice {
        id: "folder-open",
        icon: LucideIcon::FolderOpen,
    },
    SessionIconChoice {
        id: "folder-plus",
        icon: LucideIcon::FolderPlus,
    },
    SessionIconChoice {
        id: "folder-sync",
        icon: LucideIcon::FolderSync,
    },
    SessionIconChoice {
        id: "gauge",
        icon: LucideIcon::Gauge,
    },
    SessionIconChoice {
        id: "git-fork",
        icon: LucideIcon::GitFork,
    },
    SessionIconChoice {
        id: "hard-drive",
        icon: LucideIcon::HardDrive,
    },
    SessionIconChoice {
        id: "hash",
        icon: LucideIcon::Hash,
    },
    SessionIconChoice {
        id: "history",
        icon: LucideIcon::History,
    },
    SessionIconChoice {
        id: "home",
        icon: LucideIcon::Home,
    },
    SessionIconChoice {
        id: "image",
        icon: LucideIcon::Image,
    },
    SessionIconChoice {
        id: "inbox",
        icon: LucideIcon::Inbox,
    },
    SessionIconChoice {
        id: "key",
        icon: LucideIcon::Key,
    },
    SessionIconChoice {
        id: "key-round",
        icon: LucideIcon::KeyRound,
    },
    SessionIconChoice {
        id: "keyboard",
        icon: LucideIcon::Keyboard,
    },
    SessionIconChoice {
        id: "layers",
        icon: LucideIcon::Layers,
    },
    SessionIconChoice {
        id: "layout-list",
        icon: LucideIcon::LayoutList,
    },
    SessionIconChoice {
        id: "link",
        icon: LucideIcon::Link2,
    },
    SessionIconChoice {
        id: "list-checks",
        icon: LucideIcon::ListChecks,
    },
    SessionIconChoice {
        id: "list-tree",
        icon: LucideIcon::ListTree,
    },
    SessionIconChoice {
        id: "lock",
        icon: LucideIcon::Lock,
    },
    SessionIconChoice {
        id: "memory-stick",
        icon: LucideIcon::MemoryStick,
    },
    SessionIconChoice {
        id: "message-square",
        icon: LucideIcon::MessageSquare,
    },
    SessionIconChoice {
        id: "monitor",
        icon: LucideIcon::Monitor,
    },
    SessionIconChoice {
        id: "network",
        icon: LucideIcon::Network,
    },
    SessionIconChoice {
        id: "pin",
        icon: LucideIcon::Pin,
    },
    SessionIconChoice {
        id: "power",
        icon: LucideIcon::Power,
    },
    SessionIconChoice {
        id: "puzzle",
        icon: LucideIcon::Puzzle,
    },
    SessionIconChoice {
        id: "radio",
        icon: LucideIcon::Radio,
    },
    SessionIconChoice {
        id: "refresh",
        icon: LucideIcon::RefreshCw,
    },
    SessionIconChoice {
        id: "rocket",
        icon: LucideIcon::Rocket,
    },
    SessionIconChoice {
        id: "save",
        icon: LucideIcon::Save,
    },
    SessionIconChoice {
        id: "search",
        icon: LucideIcon::Search,
    },
    SessionIconChoice {
        id: "server",
        icon: LucideIcon::Server,
    },
    SessionIconChoice {
        id: "shield",
        icon: LucideIcon::Shield,
    },
    SessionIconChoice {
        id: "shield-alert",
        icon: LucideIcon::ShieldAlert,
    },
    SessionIconChoice {
        id: "shield-check",
        icon: LucideIcon::ShieldCheck,
    },
    SessionIconChoice {
        id: "shield-off",
        icon: LucideIcon::ShieldOff,
    },
    SessionIconChoice {
        id: "sparkles",
        icon: LucideIcon::Sparkles,
    },
    SessionIconChoice {
        id: "split-horizontal",
        icon: LucideIcon::SplitSquareHorizontal,
    },
    SessionIconChoice {
        id: "split-vertical",
        icon: LucideIcon::SplitSquareVertical,
    },
    SessionIconChoice {
        id: "star",
        icon: LucideIcon::Star,
    },
    SessionIconChoice {
        id: "stop-circle",
        icon: LucideIcon::StopCircle,
    },
    SessionIconChoice {
        id: "terminal",
        icon: LucideIcon::Terminal,
    },
    SessionIconChoice {
        id: "upload",
        icon: LucideIcon::Upload,
    },
    SessionIconChoice {
        id: "wifi",
        icon: LucideIcon::Wifi,
    },
    SessionIconChoice {
        id: "wifi-off",
        icon: LucideIcon::WifiOff,
    },
    SessionIconChoice {
        id: "wrench",
        icon: LucideIcon::Wrench,
    },
    SessionIconChoice {
        id: "zap",
        icon: LucideIcon::Zap,
    },
];

pub fn session_icon_from_id(icon_id: Option<&str>) -> Option<SessionIcon> {
    let icon_id = icon_id?.trim();
    if let Some(icon) = DISTRO_ICONS.iter().find(|icon| icon.id == icon_id) {
        return Some(SessionIcon::Distro(icon));
    }
    let legacy_icon = match icon_id {
        "database" => Some(LucideIcon::Archive),
        "docker" => Some(LucideIcon::Layers),
        "kubernetes" => Some(LucideIcon::Puzzle),
        _ => None,
    };
    if legacy_icon.is_some() {
        return legacy_icon.map(SessionIcon::Lucide);
    }
    SESSION_ICON_CHOICES
        .iter()
        .find(|choice| choice.id == icon_id)
        .map(|choice| SessionIcon::Lucide(choice.icon))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distro_resolution_preserves_manual_icons_and_does_not_guess_derivatives() {
        for (name, id) in [
            ("Ubuntu 24.04 LTS", "ubuntu"),
            ("Arch Linux", "archlinux"),
            ("archlinux", "archlinux"),
            ("Debian GNU/Linux 13 (trixie)", "debian"),
            ("Gentoo Linux", "gentoo"),
            ("NixOS 25.11", "nixos"),
            ("Rocky Linux 9.6 (Blue Onyx)", "rocky"),
            ("Linux Mint 22.2", "linuxmint"),
            ("Linux Mint (based on Debian)", "linuxmint"),
            ("linuxmint", "linuxmint"),
            ("AlmaLinux 9.4 (Seafoam Ocelot)", "almalinux"),
            ("openSUSE Tumbleweed", "opensuse"),
            ("openSUSE Leap 15.6", "opensuse"),
            ("Alpine Linux v3.21", "alpine"),
            ("Fedora Linux 41 (Workstation Edition)", "fedora"),
            ("CentOS Stream 9", "centos"),
            ("Kali GNU/Linux Rolling", "kali"),
            ("Manjaro Linux", "manjaro"),
            ("EndeavourOS", "endeavouros"),
            ("CachyOS Linux", "cachyos"),
            ("Void Linux", "void"),
            ("Deepin 25", "deepin"),
            ("Pop!_OS 22.04 LTS", "popos"),
            ("elementary OS 8", "elementary"),
            ("Zorin OS 17.2", "zorin"),
            ("Artix Linux", "artix"),
            ("FreeBSD 14.2-RELEASE", "freebsd"),
            ("OpenBSD 7.6", "openbsd"),
            ("OpenWrt 23.05.5", "openwrt"),
            ("Proxmox VE 8.3", "proxmox"),
            ("TrueNAS SCALE 24.10", "truenas"),
            ("Unraid OS 7.0", "unraid"),
            ("Raspberry Pi OS", "raspberrypi"),
            ("NetBSD 10.0", "netbsd"),
            ("OPNsense 24.7", "opnsense"),
            ("Talos Linux v1.8", "talos"),
            ("Parrot OS 6.2", "parrot"),
            ("Parrot Security 6.2", "parrot"),
            ("Qubes OS R4.2", "qubesos"),
            ("Solus 4.6", "solus"),
            ("Kubuntu 24.04 LTS", "kubuntu"),
            ("Xubuntu 24.04 LTS", "xubuntu"),
            ("Lubuntu 24.04 LTS", "lubuntu"),
            ("Android 15", "android"),
        ] {
            let SessionIcon::Distro(icon) = resolved_session_icon(None, Some(name)) else {
                panic!("missing distribution icon for {name}");
            };
            assert_eq!(icon.id, id, "{name}");
        }
        assert_eq!(
            resolved_session_icon(Some("terminal"), Some("Debian GNU/Linux")),
            SessionIcon::Lucide(LucideIcon::Terminal)
        );
        let SessionIcon::Distro(manual) =
            resolved_session_icon(Some("gentoo"), Some("Debian GNU/Linux"))
        else {
            panic!("manual distribution icon was not preserved");
        };
        assert_eq!(manual.id, "gentoo");
        for name in [
            "Ubuntu-like Linux",
            "Archcraft Linux",
            "Linux Mintish",
            "LMDE (based on Debian)",
            "unknown",
            "",
        ] {
            assert_eq!(
                resolved_session_icon(None, Some(name)),
                SessionIcon::Lucide(LucideIcon::Server)
            );
        }
        assert_eq!(
            resolved_session_icon(Some("unavailable-icon"), Some("NixOS")),
            SessionIcon::Lucide(LucideIcon::Server)
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DistroIcon {
    pub id: &'static str,
    pub name: &'static str,
    pub path: &'static str,
}

// Distribution artwork is bundled with source attribution and brand usage notes.
pub const DISTRO_ICONS: &[DistroIcon] = &[
    DistroIcon {
        id: "ubuntu",
        name: "Ubuntu",
        path: "distro-icons/ubuntu.svg",
    },
    DistroIcon {
        id: "archlinux",
        name: "Arch Linux",
        path: "distro-icons/archlinux.svg",
    },
    DistroIcon {
        id: "debian",
        name: "Debian",
        path: "distro-icons/debian.svg",
    },
    DistroIcon {
        id: "gentoo",
        name: "Gentoo",
        path: "distro-icons/gentoo.svg",
    },
    DistroIcon {
        id: "nixos",
        name: "NixOS",
        path: "distro-icons/nixos.svg",
    },
    DistroIcon {
        id: "rocky",
        name: "Rocky Linux",
        path: "distro-icons/rocky.svg",
    },
    DistroIcon {
        id: "linuxmint",
        name: "Linux Mint",
        path: "distro-icons/linuxmint.svg",
    },
    DistroIcon {
        id: "almalinux",
        name: "AlmaLinux",
        path: "distro-icons/almalinux.svg",
    },
    DistroIcon {
        id: "opensuse",
        name: "openSUSE",
        path: "distro-icons/opensuse.svg",
    },
    DistroIcon {
        id: "alpine",
        name: "Alpine Linux",
        path: "distro-icons/alpine.svg",
    },
    DistroIcon {
        id: "fedora",
        name: "Fedora",
        path: "distro-icons/fedora.svg",
    },
    DistroIcon {
        id: "centos",
        name: "CentOS",
        path: "distro-icons/centos.svg",
    },
    DistroIcon {
        id: "kali",
        name: "Kali Linux",
        path: "distro-icons/kali.svg",
    },
    DistroIcon {
        id: "manjaro",
        name: "Manjaro",
        path: "distro-icons/manjaro.svg",
    },
    DistroIcon {
        id: "endeavouros",
        name: "EndeavourOS",
        path: "distro-icons/endeavouros.svg",
    },
    DistroIcon {
        id: "cachyos",
        name: "CachyOS",
        path: "distro-icons/cachyos.svg",
    },
    DistroIcon {
        id: "void",
        name: "Void Linux",
        path: "distro-icons/void.svg",
    },
    DistroIcon {
        id: "deepin",
        name: "Deepin",
        path: "distro-icons/deepin.svg",
    },
    DistroIcon {
        id: "popos",
        name: "Pop!_OS",
        path: "distro-icons/popos.svg",
    },
    DistroIcon {
        id: "elementary",
        name: "elementary OS",
        path: "distro-icons/elementary.svg",
    },
    DistroIcon {
        id: "zorin",
        name: "Zorin OS",
        path: "distro-icons/zorin.svg",
    },
    DistroIcon {
        id: "artix",
        name: "Artix Linux",
        path: "distro-icons/artix.svg",
    },
    DistroIcon {
        id: "freebsd",
        name: "FreeBSD",
        path: "distro-icons/freebsd.svg",
    },
    DistroIcon {
        id: "openbsd",
        name: "OpenBSD",
        path: "distro-icons/openbsd.svg",
    },
    DistroIcon {
        id: "openwrt",
        name: "OpenWrt",
        path: "distro-icons/openwrt.svg",
    },
    DistroIcon {
        id: "proxmox",
        name: "Proxmox VE",
        path: "distro-icons/proxmox.svg",
    },
    DistroIcon {
        id: "truenas",
        name: "TrueNAS",
        path: "distro-icons/truenas.svg",
    },
    DistroIcon {
        id: "unraid",
        name: "Unraid",
        path: "distro-icons/unraid.svg",
    },
    DistroIcon {
        id: "raspberrypi",
        name: "Raspberry Pi OS",
        path: "distro-icons/raspberrypi.svg",
    },
    DistroIcon {
        id: "netbsd",
        name: "NetBSD",
        path: "distro-icons/netbsd.svg",
    },
    DistroIcon {
        id: "opnsense",
        name: "OPNsense",
        path: "distro-icons/opnsense.svg",
    },
    DistroIcon {
        id: "talos",
        name: "Talos Linux",
        path: "distro-icons/talos.svg",
    },
    DistroIcon {
        id: "parrot",
        name: "Parrot OS",
        path: "distro-icons/parrot.svg",
    },
    DistroIcon {
        id: "qubesos",
        name: "Qubes OS",
        path: "distro-icons/qubesos.svg",
    },
    DistroIcon {
        id: "solus",
        name: "Solus",
        path: "distro-icons/solus.svg",
    },
    DistroIcon {
        id: "kubuntu",
        name: "Kubuntu",
        path: "distro-icons/kubuntu.svg",
    },
    DistroIcon {
        id: "xubuntu",
        name: "Xubuntu",
        path: "distro-icons/xubuntu.svg",
    },
    DistroIcon {
        id: "lubuntu",
        name: "Lubuntu",
        path: "distro-icons/lubuntu.svg",
    },
    DistroIcon {
        id: "android",
        name: "Android",
        path: "distro-icons/android.svg",
    },
];
