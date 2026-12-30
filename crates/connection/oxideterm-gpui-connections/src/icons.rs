use gpui::{
    AnyElement, IntoElement, ParentElement, Rgba, Styled, StyledImage, div, img, px, rgb, rgba,
};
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

/// Dimming applied to distro brand artwork when its row is unlit. Kept high
/// enough that both multi-color logos and dark-surface tinted icons stay above
/// WCAG 3:1 graphical contrast on dark themes while still distinguishing active rows.
pub const UNLIT_DISTRO_OPACITY: f32 = 0.78;

/// Minimum contrast ratio for inactive/unselected monochrome icons against
/// their immediate surface (WCAG 3:1 non-text floor plus margin at 14-18px).
const MIN_UNLIT_ICON_CONTRAST: f32 = 3.5;

fn srgb_channel_linear(channel: u8) -> f32 {
    let c = channel as f32 / 255.0;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(rgb24: u32) -> f32 {
    let r = srgb_channel_linear(((rgb24 >> 16) & 0xff) as u8);
    let g = srgb_channel_linear(((rgb24 >> 8) & 0xff) as u8);
    let b = srgb_channel_linear((rgb24 & 0xff) as u8);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(crate) fn contrast_ratio(a: u32, b: u32) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Returns whether a 24-bit RGB background surface is dark enough that dark
/// monochrome brand artwork needs a lifted tint to remain legible.
pub fn is_dark_surface(rgb24: u32) -> bool {
    relative_luminance(rgb24) < 0.20
}

fn blend_rgb24(from: u32, to: u32, t: f32) -> u32 {
    let mix = |shift: u32| -> u32 {
        let a = ((from >> shift) & 0xff) as f32;
        let b = ((to >> shift) & 0xff) as f32;
        (a + (b - a) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

pub(crate) fn readable_unlit_icon_rgb(muted: u32, primary: u32, surface: u32) -> u32 {
    if contrast_ratio(muted, surface) >= MIN_UNLIT_ICON_CONTRAST {
        return muted;
    }
    for step in 1..=8 {
        let candidate = blend_rgb24(muted, primary, step as f32 / 8.0);
        if contrast_ratio(candidate, surface) >= MIN_UNLIT_ICON_CONTRAST {
            return candidate;
        }
    }
    primary
}

/// Returns a legible color for inactive or unselected monochrome icons on
/// `surface`, lifting `theme.text_muted` toward `theme.text` only as far as
/// needed to clear `MIN_UNLIT_ICON_CONTRAST`.
pub fn readable_unlit_icon_color(theme: &oxideterm_theme::AppUiColors, surface: u32) -> Rgba {
    rgb(readable_unlit_icon_rgb(
        theme.text_muted,
        theme.text,
        surface,
    ))
}

impl SessionIcon {
    pub fn render(self, size: f32, color: Rgba, lit: bool, dark_surface: bool) -> AnyElement {
        match self {
            Self::Lucide(icon) => gpui::svg()
                .path(icon.path())
                .size(px(size))
                .text_color(color)
                .into_any_element(),
            Self::Distro(icon) => {
                // On dark surfaces, pure monochrome brand icons whose canonical
                // ink sinks into dark backgrounds (e.g. CentOS #262577) render
                // via the SVG alpha mask with a lifted brand-matched tint.
                if dark_surface && let Some(tint) = icon.dark_tint {
                    let alpha = if lit {
                        0xff
                    } else {
                        (UNLIT_DISTRO_OPACITY * 255.0).round() as u32
                    };
                    let tinted = rgba((tint << 8) | alpha);
                    if let Some((w, h)) = icon.viewbox_aspect {
                        let aspect = w as f32 / h as f32;
                        let (draw_w, draw_h) = if aspect >= 1.0 {
                            (size, size / aspect)
                        } else {
                            (size * aspect, size)
                        };
                        return div()
                            .size(px(size))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                gpui::svg()
                                    .path(icon.path)
                                    .w(px(draw_w))
                                    .h(px(draw_h))
                                    .text_color(tinted),
                            )
                            .into_any_element();
                    }
                    return gpui::svg()
                        .path(icon.path)
                        .size(px(size))
                        .text_color(tinted)
                        .into_any_element();
                }
                // Multi-color logos and light-surface rendering preserve the original brand artwork.
                img(icon.path)
                    .size(px(size))
                    .object_fit(gpui::ObjectFit::Contain)
                    .opacity(if lit { 1.0 } else { UNLIT_DISTRO_OPACITY })
                    .into_any_element()
            }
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
        id: "binary",
        icon: LucideIcon::Binary,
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
        id: "bookmark",
        icon: LucideIcon::Bookmark,
    },
    SessionIconChoice {
        id: "bot",
        icon: LucideIcon::Bot,
    },
    SessionIconChoice {
        id: "braces",
        icon: LucideIcon::Braces,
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
        id: "calendar-clock",
        icon: LucideIcon::CalendarClock,
    },
    SessionIconChoice {
        id: "chart-column",
        icon: LucideIcon::ChartColumn,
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
        id: "container",
        icon: LucideIcon::Container,
    },
    SessionIconChoice {
        id: "cpu",
        icon: LucideIcon::Cpu,
    },
    SessionIconChoice {
        id: "database",
        icon: LucideIcon::Database,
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
        id: "git-compare-arrows",
        icon: LucideIcon::GitCompareArrows,
    },
    SessionIconChoice {
        id: "git-fork",
        icon: LucideIcon::GitFork,
    },
    SessionIconChoice {
        id: "gpu",
        icon: LucideIcon::Gpu,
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
        id: "package",
        icon: LucideIcon::Package,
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
        id: "server-cog",
        icon: LucideIcon::ServerCog,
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
        id: "table",
        icon: LucideIcon::Table,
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
    if let Some(icon) = DISTRO_ICONS
        .iter()
        .chain(SERVICE_ICONS.iter())
        .find(|icon| icon.id == icon_id)
    {
        return Some(SessionIcon::Distro(icon));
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

    #[test]
    fn dark_theme_distro_tints_and_unlit_icon_colors_clear_contrast_floors() {
        const ONE_DARK_BG: u32 = 0x282C34;
        const ONE_DARK_ELEVATED: u32 = 0x323844;
        const ONE_DARK_MUTED: u32 = 0x5C6370;
        const ONE_DARK_TEXT: u32 = 0xABB2BF;

        assert!(is_dark_surface(ONE_DARK_BG));
        assert!(is_dark_surface(ONE_DARK_ELEVATED));
        assert!(!is_dark_surface(0xFFFFFF));
        assert!(!is_dark_surface(0xF5F6F8));

        let centos = DISTRO_ICONS
            .iter()
            .find(|icon| icon.id == "centos")
            .expect("centos distro icon must exist");
        assert!(
            centos.dark_tint.is_some(),
            "centos dark brand ink requires a lifted dark-surface tint"
        );

        for icon in DISTRO_ICONS.iter().filter(|icon| icon.dark_tint.is_some()) {
            let tint = icon.dark_tint.unwrap();
            let lit_contrast = contrast_ratio(tint, ONE_DARK_BG);
            assert!(
                lit_contrast >= 4.0,
                "{} dark tint {tint:#06X} contrast {lit_contrast:.2} is below 4.0 on One Dark",
                icon.id
            );
            let unlit_composited = blend_rgb24(ONE_DARK_BG, tint, UNLIT_DISTRO_OPACITY);
            let unlit_contrast = contrast_ratio(unlit_composited, ONE_DARK_BG);
            assert!(
                unlit_contrast >= 3.0,
                "{} unlit tint contrast {unlit_contrast:.2} is below 3.0 on One Dark",
                icon.id
            );
        }

        for surface in [ONE_DARK_BG, ONE_DARK_ELEVATED] {
            let lifted = readable_unlit_icon_rgb(ONE_DARK_MUTED, ONE_DARK_TEXT, surface);
            assert_ne!(lifted, ONE_DARK_MUTED);
            assert!(
                contrast_ratio(lifted, surface) >= MIN_UNLIT_ICON_CONTRAST,
                "lifted icon color {lifted:#06X} failed contrast floor on {surface:#06X}"
            );
        }

        // Light themes whose muted tone already clears the floor stay untouched.
        assert_eq!(
            readable_unlit_icon_rgb(0x6B7280, 0x1F2937, 0xFFFFFF),
            0x6B7280
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DistroIcon {
    pub id: &'static str,
    pub name: &'static str,
    pub path: &'static str,
    /// Lifted monochrome tint applied on dark surfaces when the canonical
    /// single-color SVG ink would lose legibility against dark backgrounds.
    pub dark_tint: Option<u32>,
    /// Explicit viewBox aspect ratio `(width, height)` for non-square SVGs so
    /// alpha-mask rendering matches `ObjectFit::Contain`.
    pub viewbox_aspect: Option<(u32, u32)>,
}

const fn distro_icon(id: &'static str, name: &'static str, path: &'static str) -> DistroIcon {
    DistroIcon {
        id,
        name,
        path,
        dark_tint: None,
        viewbox_aspect: None,
    }
}

const fn dark_tinted_distro_icon(
    id: &'static str,
    name: &'static str,
    path: &'static str,
    dark_tint: u32,
) -> DistroIcon {
    DistroIcon {
        id,
        name,
        path,
        dark_tint: Some(dark_tint),
        viewbox_aspect: None,
    }
}

// Distribution artwork is bundled with source attribution and brand usage notes.
pub const DISTRO_ICONS: &[DistroIcon] = &[
    distro_icon("ubuntu", "Ubuntu", "distro-icons/ubuntu.svg"),
    distro_icon("archlinux", "Arch Linux", "distro-icons/archlinux.svg"),
    DistroIcon {
        id: "debian",
        name: "Debian",
        path: "distro-icons/debian.svg",
        dark_tint: Some(0xF25C84),
        viewbox_aspect: Some((87, 108)),
    },
    distro_icon("gentoo", "Gentoo", "distro-icons/gentoo.svg"),
    distro_icon("nixos", "NixOS", "distro-icons/nixos.svg"),
    distro_icon("rocky", "Rocky Linux", "distro-icons/rocky.svg"),
    distro_icon("linuxmint", "Linux Mint", "distro-icons/linuxmint.svg"),
    distro_icon("almalinux", "AlmaLinux", "distro-icons/almalinux.svg"),
    distro_icon("opensuse", "openSUSE", "distro-icons/opensuse.svg"),
    dark_tinted_distro_icon(
        "alpine",
        "Alpine Linux",
        "distro-icons/alpine.svg",
        0x4DB4E6,
    ),
    distro_icon("fedora", "Fedora", "distro-icons/fedora.svg"),
    dark_tinted_distro_icon("centos", "CentOS", "distro-icons/centos.svg", 0x9B8CFF),
    dark_tinted_distro_icon("kali", "Kali Linux", "distro-icons/kali.svg", 0x7EB3D4),
    distro_icon("manjaro", "Manjaro", "distro-icons/manjaro.svg"),
    distro_icon("endeavouros", "EndeavourOS", "distro-icons/endeavouros.svg"),
    distro_icon("cachyos", "CachyOS", "distro-icons/cachyos.svg"),
    dark_tinted_distro_icon("void", "Void Linux", "distro-icons/void.svg", 0x6CBF91),
    distro_icon("deepin", "Deepin", "distro-icons/deepin.svg"),
    distro_icon("popos", "Pop!_OS", "distro-icons/popos.svg"),
    distro_icon("elementary", "elementary OS", "distro-icons/elementary.svg"),
    distro_icon("zorin", "Zorin OS", "distro-icons/zorin.svg"),
    distro_icon("artix", "Artix Linux", "distro-icons/artix.svg"),
    dark_tinted_distro_icon("freebsd", "FreeBSD", "distro-icons/freebsd.svg", 0xF46A66),
    distro_icon("openbsd", "OpenBSD", "distro-icons/openbsd.svg"),
    distro_icon("openwrt", "OpenWrt", "distro-icons/openwrt.svg"),
    distro_icon("proxmox", "Proxmox VE", "distro-icons/proxmox.svg"),
    distro_icon("truenas", "TrueNAS", "distro-icons/truenas.svg"),
    distro_icon("unraid", "Unraid", "distro-icons/unraid.svg"),
    dark_tinted_distro_icon(
        "raspberrypi",
        "Raspberry Pi OS",
        "distro-icons/raspberrypi.svg",
        0xF06488,
    ),
    distro_icon("netbsd", "NetBSD", "distro-icons/netbsd.svg"),
    distro_icon("opnsense", "OPNsense", "distro-icons/opnsense.svg"),
    distro_icon("talos", "Talos Linux", "distro-icons/talos.svg"),
    distro_icon("parrot", "Parrot OS", "distro-icons/parrot.svg"),
    dark_tinted_distro_icon("qubesos", "Qubes OS", "distro-icons/qubesos.svg", 0x6AA3F8),
    distro_icon("solus", "Solus", "distro-icons/solus.svg"),
    dark_tinted_distro_icon("kubuntu", "Kubuntu", "distro-icons/kubuntu.svg", 0x4BB2F0),
    dark_tinted_distro_icon("xubuntu", "Xubuntu", "distro-icons/xubuntu.svg", 0x5EA1FF),
    dark_tinted_distro_icon("lubuntu", "Lubuntu", "distro-icons/lubuntu.svg", 0x58A6FF),
    distro_icon("android", "Android", "distro-icons/android.svg"),
];

// Database and infrastructure brand artwork is bundled with source attribution
// and trademark usage notes (see SERVICE-ICONS-NOTICE.md); available for manual
// selection in the connection form without affecting OS detection.
pub const SERVICE_ICONS: &[DistroIcon] = &[
    dark_tinted_distro_icon(
        "postgresql",
        "PostgreSQL",
        "service-icons/postgresql.svg",
        0x6E9BFF,
    ),
    dark_tinted_distro_icon("mysql", "MySQL", "service-icons/mysql.svg", 0x6FA8D6),
    dark_tinted_distro_icon("mariadb", "MariaDB", "service-icons/mariadb.svg", 0x4EAAC8),
    dark_tinted_distro_icon("sqlite", "SQLite", "service-icons/sqlite.svg", 0x58B4E3),
    distro_icon("redis", "Redis", "service-icons/redis.svg"),
    distro_icon("mongodb", "MongoDB", "service-icons/mongodb.svg"),
    distro_icon("clickhouse", "ClickHouse", "service-icons/clickhouse.svg"),
    distro_icon("duckdb", "DuckDB", "service-icons/duckdb.svg"),
    dark_tinted_distro_icon(
        "elasticsearch",
        "Elasticsearch",
        "service-icons/elasticsearch.svg",
        0x4DB8D8,
    ),
    distro_icon("influxdb", "InfluxDB", "service-icons/influxdb.svg"),
    dark_tinted_distro_icon(
        "cassandra",
        "Cassandra",
        "service-icons/cassandra.svg",
        0x49B6DE,
    ),
    dark_tinted_distro_icon("neo4j", "Neo4j", "service-icons/neo4j.svg", 0x6BA6E8),
    dark_tinted_distro_icon(
        "cockroachdb",
        "CockroachDB",
        "service-icons/cockroachdb.svg",
        0x9B7AFF,
    ),
    distro_icon("supabase", "Supabase", "service-icons/supabase.svg"),
    distro_icon("docker", "Docker", "service-icons/docker.svg"),
    dark_tinted_distro_icon(
        "kubernetes",
        "Kubernetes",
        "service-icons/kubernetes.svg",
        0x6495FF,
    ),
    distro_icon("nginx", "Nginx", "service-icons/nginx.svg"),
];
