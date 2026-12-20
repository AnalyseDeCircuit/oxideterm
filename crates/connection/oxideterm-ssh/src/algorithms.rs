// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::borrow::Cow;

use oxideterm_connections::SshAlgorithmPreferences;
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshAlgorithmCategory {
    Kex,
    HostKey,
    Cipher,
    Mac,
    Compression,
}

impl SshAlgorithmCategory {
    pub const ALL: [Self; 5] = [
        Self::Kex,
        Self::HostKey,
        Self::Cipher,
        Self::Mac,
        Self::Compression,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Kex => "KEX",
            Self::HostKey => "host key",
            Self::Cipher => "cipher",
            Self::Mac => "MAC",
            Self::Compression => "compression",
        }
    }
}

#[derive(Debug, Error)]
pub enum SshAlgorithmPreferenceError {
    #[error("invalid SSH algorithm preferences")]
    InvalidPreferences,
    #[error("unsupported SSH {category} algorithm: {algorithm}")]
    Unsupported {
        category: &'static str,
        algorithm: String,
    },
}

pub(crate) fn baseline_preferred(legacy_compatibility: bool) -> russh::Preferred {
    let mut preferred = if legacy_compatibility {
        let mut legacy = russh::Preferred::legacy_compatibility();
        // `russh` ships `3des-cbc` behind its default `des` feature, and
        // `server_offers_legacy_cipher` already directs users to Legacy Mode
        // for 3DES-only appliances (Cisco IOS 12.x, older iLO/iDRAC, switches).
        if !legacy.cipher.contains(&russh::cipher::TRIPLE_DES_CBC) {
            let mut ciphers = legacy.cipher.into_owned();
            ciphers.push(russh::cipher::TRIPLE_DES_CBC);
            legacy.cipher = Cow::Owned(ciphers);
        }
        // `russh` enables `ssh-dss` behind its opt-in `dsa` feature for legacy
        // network appliances; keep it out of `Preferred::DEFAULT`.
        if !legacy.key.contains(&russh::keys::Algorithm::Dsa) {
            let mut keys = legacy.key.into_owned();
            keys.push(russh::keys::Algorithm::Dsa);
            legacy.key = Cow::Owned(keys);
        }
        legacy
    } else {
        russh::Preferred::DEFAULT
    };
    reorder_preferred_kex(&mut preferred);
    preferred
}

/// Prefer fixed-group KEX algorithms ahead of dynamic DH-GEX within each tier.
/// Legacy appliances (such as Cisco IOS) commonly advertise `diffie-hellman-group-exchange-sha1`
/// with a 1024-bit modulus that `russh` rejects (`min_group_size >= 2048`) with `Error::KexInit`,
/// while also supporting fixed-group `diffie-hellman-group14-sha1` or `diffie-hellman-group1-sha1`.
fn reorder_preferred_kex(preferred: &mut russh::Preferred) {
    let mut modern_fixed = Vec::new();
    let mut has_dh_gex_sha256 = false;
    let mut has_dh_g14_sha1 = false;
    let mut has_dh_g1_sha1 = false;
    let mut has_dh_gex_sha1 = false;
    let mut extensions = Vec::new();

    for &name in preferred.kex.iter() {
        if is_internal_kex_name(name.as_ref()) {
            extensions.push(name);
        } else if name == russh::kex::DH_GEX_SHA256 {
            has_dh_gex_sha256 = true;
        } else if name == russh::kex::DH_G14_SHA1 {
            has_dh_g14_sha1 = true;
        } else if name == russh::kex::DH_G1_SHA1 {
            has_dh_g1_sha1 = true;
        } else if name == russh::kex::DH_GEX_SHA1 {
            has_dh_gex_sha1 = true;
        } else {
            modern_fixed.push(name);
        }
    }

    if has_dh_gex_sha256 {
        modern_fixed.push(russh::kex::DH_GEX_SHA256);
    }
    if has_dh_g14_sha1 {
        modern_fixed.push(russh::kex::DH_G14_SHA1);
    }
    if has_dh_g1_sha1 {
        modern_fixed.push(russh::kex::DH_G1_SHA1);
    }
    if has_dh_gex_sha1 {
        modern_fixed.push(russh::kex::DH_GEX_SHA1);
    }
    modern_fixed.extend(extensions);
    preferred.kex = Cow::Owned(modern_fixed);
}

/// Selects openEuler Guomi algorithms for one connection, leaving compression unchanged.
pub fn guomi_algorithm_preferences() -> SshAlgorithmPreferences {
    SshAlgorithmPreferences {
        kex: vec!["sm2-sm3".to_string()],
        host_key: vec!["sm2".to_string()],
        cipher: vec!["sm4-ctr".to_string()],
        mac: vec!["hmac-sm3".to_string()],
        compression: Vec::new(),
    }
}

pub fn preferred_algorithms(
    legacy_compatibility: bool,
    preferences: &SshAlgorithmPreferences,
) -> Result<russh::Preferred, SshAlgorithmPreferenceError> {
    preferences
        .validate()
        .map_err(|_| SshAlgorithmPreferenceError::InvalidPreferences)?;
    let mut preferred = baseline_preferred(legacy_compatibility);

    if !preferences.kex.is_empty() {
        let mut selected = preferences
            .kex
            .iter()
            .map(|name| parse_kex(name))
            .collect::<Result<Vec<_>, _>>()?;
        // Extension markers are protocol capabilities rather than selectable KEX
        // algorithms. Preserve them even when the user replaces the visible list.
        selected.extend(
            preferred
                .kex
                .iter()
                .copied()
                .filter(|name| is_internal_kex_name(name.as_ref())),
        );
        preferred.kex = Cow::Owned(selected);
    }
    if !preferences.host_key.is_empty() {
        preferred.key = Cow::Owned(
            preferences
                .host_key
                .iter()
                .map(|name| parse_host_key(name, &preferred))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    if !preferences.cipher.is_empty() {
        preferred.cipher = Cow::Owned(
            preferences
                .cipher
                .iter()
                .map(|name| parse_cipher(name))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    if !preferences.mac.is_empty() {
        preferred.mac = Cow::Owned(
            preferences
                .mac
                .iter()
                .map(|name| parse_mac(name))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    if !preferences.compression.is_empty() {
        preferred.compression = Cow::Owned(
            preferences
                .compression
                .iter()
                .map(|name| parse_compression(name))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    Ok(preferred)
}

pub(crate) fn preferred_gex(
    legacy_compatibility: bool,
    preferences: &SshAlgorithmPreferences,
) -> russh::client::GexParams {
    if legacy_compatibility
        || preferences
            .kex
            .iter()
            .any(|name| name == "diffie-hellman-group-exchange-sha1")
    {
        // Legacy appliances may only have a 2048-bit group. The normal
        // russh minimum is 3072 bits, even when SHA-1 KEX is opted into.
        russh::client::GexParams::new(2048, 2048, 8192)
            .expect("fixed legacy GEX bounds satisfy the client configuration contract")
    } else if preferences
        .kex
        .iter()
        .any(|name| name == "diffie-hellman-group-exchange-sha256")
    {
        // Servers that only offer 2048-bit DH-GEX-SHA256 moduli (e.g. OpenSSH 6.x,
        // CentOS 7, IOS-XE) fail under russh's 3072-bit minimum when opted into explicitly.
        russh::client::GexParams::new(2048, 3072, 8192)
            .expect("explicit DH-GEX-SHA256 bounds satisfy the client configuration contract")
    } else {
        russh::client::GexParams::default()
    }
}

pub fn visible_algorithm_names(
    preferred: &russh::Preferred,
    category: SshAlgorithmCategory,
) -> Vec<String> {
    match category {
        SshAlgorithmCategory::Kex => preferred
            .kex
            .iter()
            .filter(|name| !is_internal_kex_name(name.as_ref()))
            .map(|name| name.as_ref().to_string())
            .collect(),
        SshAlgorithmCategory::HostKey => preferred
            .key
            .iter()
            .map(|name| name.as_str().to_string())
            .collect(),
        SshAlgorithmCategory::Cipher => preferred
            .cipher
            .iter()
            .map(|name| name.as_ref().to_string())
            .collect(),
        SshAlgorithmCategory::Mac => preferred
            .mac
            .iter()
            .map(|name| name.as_ref().to_string())
            .collect(),
        SshAlgorithmCategory::Compression => preferred
            .compression
            .iter()
            .map(|name| name.as_ref().to_string())
            .collect(),
    }
}

fn is_internal_kex_name(name: &str) -> bool {
    matches!(
        name,
        "ext-info-c"
            | "ext-info-s"
            | "kex-strict-c-v00@openssh.com"
            | "kex-strict-s-v00@openssh.com"
    )
}

fn parse_kex(name: &str) -> Result<russh::kex::Name, SshAlgorithmPreferenceError> {
    if name == "none" || is_internal_kex_name(name) {
        return Err(unsupported(SshAlgorithmCategory::Kex, name));
    }
    russh::kex::Name::try_from(name).map_err(|_| unsupported(SshAlgorithmCategory::Kex, name))
}

fn parse_host_key(
    name: &str,
    baseline: &russh::Preferred,
) -> Result<russh::keys::Algorithm, SshAlgorithmPreferenceError> {
    // The default offers intentionally omit SM2 and DSA, but explicit selection is supported.
    if name == russh::keys::Algorithm::Sm2.as_str() {
        return Ok(russh::keys::Algorithm::Sm2);
    }
    if name == russh::keys::Algorithm::Dsa.as_str() {
        return Ok(russh::keys::Algorithm::Dsa);
    }
    let supported = baseline
        .key
        .iter()
        .any(|algorithm| algorithm.as_str() == name)
        || russh::Preferred::DEFAULT
            .key
            .iter()
            .any(|algorithm| algorithm.as_str() == name);
    if !supported {
        return Err(unsupported(SshAlgorithmCategory::HostKey, name));
    }
    russh::keys::Algorithm::new(name).map_err(|_| unsupported(SshAlgorithmCategory::HostKey, name))
}

fn parse_cipher(name: &str) -> Result<russh::cipher::Name, SshAlgorithmPreferenceError> {
    if name == "none" || name == "clear" {
        return Err(unsupported(SshAlgorithmCategory::Cipher, name));
    }
    russh::cipher::Name::try_from(name).map_err(|_| unsupported(SshAlgorithmCategory::Cipher, name))
}

fn parse_mac(name: &str) -> Result<russh::mac::Name, SshAlgorithmPreferenceError> {
    if name == "none" {
        return Err(unsupported(SshAlgorithmCategory::Mac, name));
    }
    russh::mac::Name::try_from(name).map_err(|_| unsupported(SshAlgorithmCategory::Mac, name))
}

fn parse_compression(name: &str) -> Result<russh::compression::Name, SshAlgorithmPreferenceError> {
    russh::compression::Name::try_from(name)
        .map_err(|_| unsupported(SshAlgorithmCategory::Compression, name))
}

fn unsupported(category: SshAlgorithmCategory, algorithm: &str) -> SshAlgorithmPreferenceError {
    SshAlgorithmPreferenceError::Unsupported {
        category: category.as_str(),
        algorithm: algorithm.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guomi_preset_selects_only_explicit_algorithms() {
        let mut preferences = guomi_algorithm_preferences();
        assert_eq!(preferences.kex, ["sm2-sm3"]);
        assert_eq!(preferences.host_key, ["sm2"]);
        assert_eq!(preferences.cipher, ["sm4-ctr"]);
        assert_eq!(preferences.mac, ["hmac-sm3"]);
        assert!(preferences.compression.is_empty());

        let preferred = preferred_algorithms(false, &preferences).unwrap();
        assert_eq!(
            visible_algorithm_names(&preferred, SshAlgorithmCategory::Kex),
            ["sm2-sm3"]
        );
        assert_eq!(preferred.key.as_ref(), &[russh::keys::Algorithm::Sm2]);
        assert_eq!(preferred.cipher.as_ref(), &[russh::cipher::SM4_CTR]);
        assert_eq!(preferred.mac.as_ref(), &[russh::mac::HMAC_SM3]);
        assert_eq!(preferred.compression, russh::Preferred::DEFAULT.compression);

        preferences.cipher = vec!["sm4-cbc".to_string()];
        preferences.mac = vec!["hmac-sm3-etm@openssh.com".to_string()];
        let preferred = preferred_algorithms(false, &preferences).unwrap();
        assert_eq!(preferred.cipher.as_ref(), &[russh::cipher::SM4_CBC]);
        assert_eq!(preferred.mac.as_ref(), &[russh::mac::HMAC_SM3_ETM]);
    }

    #[test]
    fn capability_report_lists_guomi_separately_from_both_baselines() {
        let report = crate::ssh_capability_report();
        assert_eq!(report.guomi_offer.kex, ["sm2-sm3"]);
        assert_eq!(report.guomi_offer.host_key_algorithms, ["sm2"]);
        assert_eq!(report.guomi_offer.ciphers, ["sm4-ctr", "sm4-cbc"]);
        assert_eq!(
            report.guomi_offer.macs,
            ["hmac-sm3", "hmac-sm3-etm@openssh.com"]
        );
        assert!(report.guomi_offer.compression.is_empty());

        for offer in [report.default_offer, report.legacy_compatibility_offer] {
            for (baseline, guomi) in [
                (&offer.kex, &report.guomi_offer.kex),
                (
                    &offer.host_key_algorithms,
                    &report.guomi_offer.host_key_algorithms,
                ),
                (&offer.ciphers, &report.guomi_offer.ciphers),
                (&offer.macs, &report.guomi_offer.macs),
            ] {
                assert!(
                    baseline.iter().all(|name| !guomi.contains(name)),
                    "Guomi algorithms must not be offered without an explicit selection: {baseline:?}"
                );
            }
        }
    }

    #[test]
    fn custom_kex_order_keeps_protocol_extension_markers() {
        let baseline =
            visible_algorithm_names(&russh::Preferred::DEFAULT, SshAlgorithmCategory::Kex);
        let selected = vec![baseline[1].clone(), baseline[0].clone()];
        let preferences = SshAlgorithmPreferences {
            kex: selected.clone(),
            ..SshAlgorithmPreferences::default()
        };

        let preferred = preferred_algorithms(false, &preferences).unwrap();

        assert_eq!(
            visible_algorithm_names(&preferred, SshAlgorithmCategory::Kex),
            selected
        );
        assert!(
            preferred
                .kex
                .iter()
                .any(|name| name.as_ref() == "ext-info-c")
        );
        assert!(
            preferred
                .kex
                .iter()
                .any(|name| name.as_ref() == "kex-strict-c-v00@openssh.com")
        );
    }

    #[test]
    fn unsupported_algorithm_is_rejected_before_connection() {
        let preferences = SshAlgorithmPreferences {
            cipher: vec!["unsupported-cipher".to_string()],
            ..SshAlgorithmPreferences::default()
        };

        assert!(matches!(
            preferred_algorithms(false, &preferences),
            Err(SshAlgorithmPreferenceError::Unsupported { .. })
        ));
    }

    #[test]
    fn baseline_kex_prefers_fixed_dh_groups_ahead_of_group_exchange() {
        let default_kex = visible_algorithm_names(
            &preferred_algorithms(false, &SshAlgorithmPreferences::default()).unwrap(),
            SshAlgorithmCategory::Kex,
        );
        let pos = |list: &[String], name: &str| {
            list.iter()
                .position(|entry| entry == name)
                .unwrap_or_else(|| panic!("missing KEX algorithm {name}"))
        };
        assert!(
            pos(&default_kex, "diffie-hellman-group14-sha256")
                < pos(&default_kex, "diffie-hellman-group-exchange-sha256")
        );
        assert!(
            pos(&default_kex, "ecdh-sha2-nistp256")
                < pos(&default_kex, "diffie-hellman-group-exchange-sha256")
        );
        assert!(!default_kex.iter().any(|name| name.ends_with("-sha1")));

        let legacy_kex = visible_algorithm_names(
            &preferred_algorithms(true, &SshAlgorithmPreferences::default()).unwrap(),
            SshAlgorithmCategory::Kex,
        );
        let legacy_tail = &legacy_kex[legacy_kex.len() - 3..];
        assert_eq!(
            legacy_tail,
            [
                "diffie-hellman-group14-sha1",
                "diffie-hellman-group1-sha1",
                "diffie-hellman-group-exchange-sha1",
            ]
        );
        let report = crate::ssh_capability_report();
        assert_eq!(report.legacy_compatibility_offer.kex, legacy_kex);
        assert!(
            !report
                .default_offer
                .ciphers
                .iter()
                .any(|name| name == "3des-cbc")
        );
        assert_eq!(
            report
                .legacy_compatibility_offer
                .ciphers
                .last()
                .map(String::as_str),
            Some("3des-cbc")
        );
        assert!(
            !report
                .default_offer
                .host_key_algorithms
                .iter()
                .any(|name| name == "ssh-dss")
        );
        assert_eq!(
            report
                .legacy_compatibility_offer
                .host_key_algorithms
                .last()
                .map(String::as_str),
            Some("ssh-dss")
        );
        let explicit_dsa = preferred_algorithms(
            false,
            &SshAlgorithmPreferences {
                host_key: vec!["ssh-dss".to_string()],
                ..SshAlgorithmPreferences::default()
            },
        )
        .unwrap();
        assert_eq!(explicit_dsa.key.as_ref(), &[russh::keys::Algorithm::Dsa]);
        assert!(
            report
                .post_quantum_offer
                .kex
                .iter()
                .any(|name| name == "mlkem768nistp256-sha256")
        );
        assert!(
            report
                .post_quantum_offer
                .kex
                .iter()
                .any(|name| name == "mlkem1024nistp384-sha384")
        );
        assert!(
            report
                .default_offer
                .host_key_algorithms
                .iter()
                .any(|name| name == "ssh-mldsa44-ed25519")
        );
        assert!(
            report
                .default_offer
                .host_key_algorithms
                .iter()
                .any(|name| name == "ssh-mldsa87-p384")
        );
        let explicit_pq = preferred_algorithms(
            false,
            &SshAlgorithmPreferences {
                kex: vec![
                    "mlkem768nistp256-sha256".to_string(),
                    "mlkem1024nistp384-sha384".to_string(),
                ],
                ..SshAlgorithmPreferences::default()
            },
        )
        .unwrap();
        assert_eq!(
            visible_algorithm_names(&explicit_pq, SshAlgorithmCategory::Kex),
            ["mlkem768nistp256-sha256", "mlkem1024nistp384-sha384"]
        );
    }
}
