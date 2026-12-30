use std::borrow::Cow;

use crate::bundled_fonts::BundledTerminalFace;
use anyhow::Result;
use gpui::{AssetSource, SharedString};
use oxideterm_gpui_shell::PortableAssets;

// SVG has its own font database; only regular faces are needed for its bundled fallbacks.
const SVG_FONTS: &[(&str, BundledTerminalFace)] = &[
    (
        "fonts/JetBrainsMono/JetBrainsMonoNerdFontMono-Subset-Regular.ttf",
        BundledTerminalFace::JetBrainsRegular,
    ),
    (
        "fonts/MapleMono/MapleMono-NF-CN-Subset-Regular.ttf",
        BundledTerminalFace::MapleRegular,
    ),
];

pub(crate) use oxideterm_gpui_ui::icons::LucideIcon;

pub(crate) struct NativeAssets;

impl AssetSource for NativeAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, face)) = SVG_FONTS.iter().find(|(name, _)| *name == path) {
            return face.load().map(Some);
        }
        let distro: Option<&'static [u8]> = match path {
            "distro-icons/ubuntu.svg" => {
                Some(include_bytes!("../resources/distro-icons/ubuntu.svg"))
            }
            "distro-icons/archlinux.svg" => {
                Some(include_bytes!("../resources/distro-icons/archlinux.svg"))
            }
            "distro-icons/debian.svg" => {
                Some(include_bytes!("../resources/distro-icons/debian.svg"))
            }
            "distro-icons/gentoo.svg" => {
                Some(include_bytes!("../resources/distro-icons/gentoo.svg"))
            }
            "distro-icons/nixos.svg" => Some(include_bytes!("../resources/distro-icons/nixos.svg")),
            "distro-icons/rocky.svg" => Some(include_bytes!("../resources/distro-icons/rocky.svg")),
            "distro-icons/linuxmint.svg" => {
                Some(include_bytes!("../resources/distro-icons/linuxmint.svg"))
            }
            "distro-icons/almalinux.svg" => {
                Some(include_bytes!("../resources/distro-icons/almalinux.svg"))
            }
            "distro-icons/opensuse.svg" => {
                Some(include_bytes!("../resources/distro-icons/opensuse.svg"))
            }
            "distro-icons/alpine.svg" => {
                Some(include_bytes!("../resources/distro-icons/alpine.svg"))
            }
            "distro-icons/fedora.svg" => {
                Some(include_bytes!("../resources/distro-icons/fedora.svg"))
            }
            "distro-icons/centos.svg" => {
                Some(include_bytes!("../resources/distro-icons/centos.svg"))
            }
            "distro-icons/kali.svg" => Some(include_bytes!("../resources/distro-icons/kali.svg")),
            "distro-icons/manjaro.svg" => {
                Some(include_bytes!("../resources/distro-icons/manjaro.svg"))
            }
            "distro-icons/endeavouros.svg" => {
                Some(include_bytes!("../resources/distro-icons/endeavouros.svg"))
            }
            "distro-icons/cachyos.svg" => {
                Some(include_bytes!("../resources/distro-icons/cachyos.svg"))
            }
            "distro-icons/void.svg" => Some(include_bytes!("../resources/distro-icons/void.svg")),
            "distro-icons/deepin.svg" => {
                Some(include_bytes!("../resources/distro-icons/deepin.svg"))
            }
            "distro-icons/popos.svg" => Some(include_bytes!("../resources/distro-icons/popos.svg")),
            "distro-icons/elementary.svg" => {
                Some(include_bytes!("../resources/distro-icons/elementary.svg"))
            }
            "distro-icons/zorin.svg" => Some(include_bytes!("../resources/distro-icons/zorin.svg")),
            "distro-icons/artix.svg" => Some(include_bytes!("../resources/distro-icons/artix.svg")),
            "distro-icons/freebsd.svg" => {
                Some(include_bytes!("../resources/distro-icons/freebsd.svg"))
            }
            "distro-icons/openbsd.svg" => {
                Some(include_bytes!("../resources/distro-icons/openbsd.svg"))
            }
            "distro-icons/openwrt.svg" => {
                Some(include_bytes!("../resources/distro-icons/openwrt.svg"))
            }
            "distro-icons/proxmox.svg" => {
                Some(include_bytes!("../resources/distro-icons/proxmox.svg"))
            }
            "distro-icons/truenas.svg" => {
                Some(include_bytes!("../resources/distro-icons/truenas.svg"))
            }
            "distro-icons/unraid.svg" => {
                Some(include_bytes!("../resources/distro-icons/unraid.svg"))
            }
            "distro-icons/raspberrypi.svg" => {
                Some(include_bytes!("../resources/distro-icons/raspberrypi.svg"))
            }
            "distro-icons/netbsd.svg" => {
                Some(include_bytes!("../resources/distro-icons/netbsd.svg"))
            }
            "distro-icons/opnsense.svg" => {
                Some(include_bytes!("../resources/distro-icons/opnsense.svg"))
            }
            "distro-icons/talos.svg" => Some(include_bytes!("../resources/distro-icons/talos.svg")),
            "distro-icons/parrot.svg" => {
                Some(include_bytes!("../resources/distro-icons/parrot.svg"))
            }
            "distro-icons/qubesos.svg" => {
                Some(include_bytes!("../resources/distro-icons/qubesos.svg"))
            }
            "distro-icons/solus.svg" => Some(include_bytes!("../resources/distro-icons/solus.svg")),
            "distro-icons/kubuntu.svg" => {
                Some(include_bytes!("../resources/distro-icons/kubuntu.svg"))
            }
            "distro-icons/xubuntu.svg" => {
                Some(include_bytes!("../resources/distro-icons/xubuntu.svg"))
            }
            "distro-icons/lubuntu.svg" => {
                Some(include_bytes!("../resources/distro-icons/lubuntu.svg"))
            }
            "distro-icons/android.svg" => {
                Some(include_bytes!("../resources/distro-icons/android.svg"))
            }
            "service-icons/postgresql.svg" => {
                Some(include_bytes!("../resources/service-icons/postgresql.svg"))
            }
            "service-icons/mysql.svg" => {
                Some(include_bytes!("../resources/service-icons/mysql.svg"))
            }
            "service-icons/mariadb.svg" => {
                Some(include_bytes!("../resources/service-icons/mariadb.svg"))
            }
            "service-icons/sqlite.svg" => {
                Some(include_bytes!("../resources/service-icons/sqlite.svg"))
            }
            "service-icons/redis.svg" => {
                Some(include_bytes!("../resources/service-icons/redis.svg"))
            }
            "service-icons/mongodb.svg" => {
                Some(include_bytes!("../resources/service-icons/mongodb.svg"))
            }
            "service-icons/clickhouse.svg" => {
                Some(include_bytes!("../resources/service-icons/clickhouse.svg"))
            }
            "service-icons/duckdb.svg" => {
                Some(include_bytes!("../resources/service-icons/duckdb.svg"))
            }
            "service-icons/elasticsearch.svg" => Some(include_bytes!(
                "../resources/service-icons/elasticsearch.svg"
            )),
            "service-icons/influxdb.svg" => {
                Some(include_bytes!("../resources/service-icons/influxdb.svg"))
            }
            "service-icons/cassandra.svg" => {
                Some(include_bytes!("../resources/service-icons/cassandra.svg"))
            }
            "service-icons/neo4j.svg" => {
                Some(include_bytes!("../resources/service-icons/neo4j.svg"))
            }
            "service-icons/cockroachdb.svg" => {
                Some(include_bytes!("../resources/service-icons/cockroachdb.svg"))
            }
            "service-icons/supabase.svg" => {
                Some(include_bytes!("../resources/service-icons/supabase.svg"))
            }
            "service-icons/docker.svg" => {
                Some(include_bytes!("../resources/service-icons/docker.svg"))
            }
            "service-icons/kubernetes.svg" => {
                Some(include_bytes!("../resources/service-icons/kubernetes.svg"))
            }
            "service-icons/nginx.svg" => {
                Some(include_bytes!("../resources/service-icons/nginx.svg"))
            }
            _ => None,
        };
        if let Some(bytes) = distro {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        let svg = match path {
            "window-controls/minimize.svg" => WINDOW_CONTROL_MINIMIZE,
            "window-controls/maximize.svg" => WINDOW_CONTROL_MAXIMIZE,
            "window-controls/restore.svg" => WINDOW_CONTROL_RESTORE,
            "window-controls/close.svg" => WINDOW_CONTROL_CLOSE,
            _ => return PortableAssets.load(path),
        };
        Ok(Some(Cow::Borrowed(svg.as_bytes())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        if path == "fonts" {
            return Ok(SVG_FONTS
                .iter()
                .map(|(path, _)| SharedString::from(*path))
                .collect());
        }
        PortableAssets.list(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_gpui_connections::icons::DISTRO_ICONS;

    #[test]
    fn distribution_assets_render_in_color_through_the_native_image_pipeline() {
        let assets = NativeAssets;
        let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(NativeAssets));
        for icon in DISTRO_ICONS {
            let bytes = assets
                .load(icon.path)
                .unwrap()
                .expect("bundled distribution icon");
            let svg = renderer.parse_svg(&bytes).unwrap();
            let image = renderer
                .render_parsed(
                    &svg,
                    gpui::SvgSize::Size(gpui::Size::new(
                        gpui::DevicePixels(24),
                        gpui::DevicePixels(24),
                    )),
                )
                .unwrap();
            assert!(
                image.as_bytes(0).unwrap().chunks_exact(4).any(|pixel| {
                    let brightest = pixel[0].max(pixel[1]).max(pixel[2]);
                    let darkest = pixel[0].min(pixel[1]).min(pixel[2]);
                    pixel[3] > 128 && brightest - darkest > 20
                }),
                "{} lost its brand colors",
                icon.id
            );
        }
    }

    #[test]
    fn svg_font_assets_are_loadable_and_keep_latin_and_cjk_coverage() {
        let assets = NativeAssets;
        let paths = assets.list("fonts").unwrap();
        let expected = [
            (
                "fonts/JetBrainsMono/JetBrainsMonoNerdFontMono-Subset-Regular.ttf",
                oxideterm_settings::JETBRAINS_MONO_SUBSET_FAMILY,
                'A',
            ),
            (
                "fonts/MapleMono/MapleMono-NF-CN-Subset-Regular.ttf",
                oxideterm_settings::MAPLE_MONO_SUBSET_FAMILY,
                '中',
            ),
        ];
        assert_eq!(
            paths
                .iter()
                .map(|path| path.as_ref())
                .collect::<Vec<&str>>(),
            expected
                .iter()
                .map(|(path, _, _)| *path)
                .collect::<Vec<_>>()
        );
        for (path, family, glyph) in expected {
            let data = assets.load(path).unwrap().unwrap();
            let face = ttf_parser::Face::parse(&data, 0).unwrap();
            assert!(
                face.names()
                    .into_iter()
                    .any(|name| name.name_id == ttf_parser::name_id::FAMILY
                        && name.to_string().as_deref() == Some(family))
            );
            assert!(
                face.glyph_index(glyph).is_some(),
                "{family} must cover {glyph}"
            );
        }
    }
}

const WINDOW_CONTROL_MINIMIZE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="square"><path d="M2.5 6.5h7"/></svg>"#;
const WINDOW_CONTROL_MAXIMIZE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1"><rect x="2.5" y="2.5" width="7" height="7"/></svg>"#;
const WINDOW_CONTROL_RESTORE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1" stroke-linejoin="miter"><path d="M4.5 2.5h5v5"/><rect x="2.5" y="4.5" width="5" height="5"/></svg>"#;
const WINDOW_CONTROL_CLOSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="square"><path d="m2.5 2.5 7 7M9.5 2.5l-7 7"/></svg>"#;
