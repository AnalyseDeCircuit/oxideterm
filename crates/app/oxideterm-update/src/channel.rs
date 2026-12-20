// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_settings::{UpdateChannel, UpdateSource};
use serde::Deserialize;

pub const STABLE_UPDATE_ENDPOINT: &str =
    "https://github.com/AnalyseDeCircuit/oxideterm/releases/latest/download/latest.json";
pub const BETA_UPDATE_ENDPOINT: &str =
    "https://github.com/AnalyseDeCircuit/oxideterm/releases/download/updater-beta/latest.json";

pub const GITHUB_RELEASE_DOWNLOAD_PREFIX: &str =
    "https://github.com/AnalyseDeCircuit/oxideterm/releases/download/";
pub const ATOMGIT_RELEASE_DOWNLOAD_PREFIX: &str =
    "https://atomgit.com/AnalyseDeCircuit/oxideterm/releases/download/";
pub const ATOMGIT_LATEST_RELEASE_API_URL: &str =
    "https://api.atomgit.com/api/v5/repos/AnalyseDeCircuit/oxideterm/releases/latest";
pub const ATOMGIT_BETA_UPDATE_ENDPOINT: &str =
    "https://atomgit.com/AnalyseDeCircuit/oxideterm/releases/download/updater-beta/latest.json";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UpdateEndpoint {
    pub channel: UpdateChannel,
    pub url: &'static str,
}

pub fn endpoint_for_channel(channel: UpdateChannel) -> UpdateEndpoint {
    let url = match channel {
        UpdateChannel::Stable => STABLE_UPDATE_ENDPOINT,
        UpdateChannel::Beta => BETA_UPDATE_ENDPOINT,
    };
    UpdateEndpoint { channel, url }
}

/// Rewrites an official OxideTerm release download URL to the selected download
/// source while leaving unrecognized origins untouched.
pub fn rewrite_download_url_for_source(url: &str, source: UpdateSource) -> String {
    match source {
        UpdateSource::Auto => url.to_string(),
        UpdateSource::Github => {
            if let Some(rest) = url.strip_prefix(ATOMGIT_RELEASE_DOWNLOAD_PREFIX) {
                format!("{GITHUB_RELEASE_DOWNLOAD_PREFIX}{rest}")
            } else {
                url.to_string()
            }
        }
        UpdateSource::Atomgit => {
            if let Some(rest) = url.strip_prefix(GITHUB_RELEASE_DOWNLOAD_PREFIX) {
                format!("{ATOMGIT_RELEASE_DOWNLOAD_PREFIX}{rest}")
            } else {
                url.to_string()
            }
        }
    }
}

#[derive(Debug, Deserialize)]
struct AtomGitReleaseSummary {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    assets: Vec<AtomGitReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct AtomGitReleaseAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

/// Extracts the AtomGit `latest.json` download URL from AtomGit's
/// `/releases/latest` JSON payload. AtomGit does not serve GitHub-style
/// `/releases/latest/download/<file>` redirects, so stable checks resolve the
/// latest mirrored tag first.
pub(crate) fn atomgit_manifest_url_from_latest_release(bytes: &[u8]) -> Result<String, String> {
    let release: AtomGitReleaseSummary = serde_json::from_slice(bytes)
        .map_err(|error| format!("parse AtomGit latest release metadata failed: {error}"))?;

    if let Some(asset) = release.assets.iter().find(|asset| {
        asset.name == "latest.json"
            && asset
                .browser_download_url
                .starts_with(ATOMGIT_RELEASE_DOWNLOAD_PREFIX)
    }) {
        return Ok(asset.browser_download_url.clone());
    }

    let tag = release.tag_name.trim();
    if tag.is_empty()
        || tag.contains('/')
        || tag.contains('\\')
        || tag.contains('?')
        || tag.contains('#')
        || tag.contains("..")
        || tag.chars().any(char::is_whitespace)
    {
        return Err("AtomGit latest release metadata missing a valid tag_name".to_string());
    }

    Ok(format!(
        "{ATOMGIT_RELEASE_DOWNLOAD_PREFIX}{tag}/latest.json"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_official_release_urls_between_sources_without_touching_external_hosts() {
        let github_url = "https://github.com/AnalyseDeCircuit/oxideterm/releases/download/v2.5.0/OxideTerm_2.5.0_macos_arm64.app.tar.gz";
        let atomgit_url = "https://atomgit.com/AnalyseDeCircuit/oxideterm/releases/download/v2.5.0/OxideTerm_2.5.0_macos_arm64.app.tar.gz";
        let external_url = "https://mirror.example.invalid/OxideTerm.tar.gz";

        let cases = [
            (github_url, UpdateSource::Auto, github_url),
            (atomgit_url, UpdateSource::Auto, atomgit_url),
            (github_url, UpdateSource::Atomgit, atomgit_url),
            (atomgit_url, UpdateSource::Atomgit, atomgit_url),
            (atomgit_url, UpdateSource::Github, github_url),
            (github_url, UpdateSource::Github, github_url),
            (external_url, UpdateSource::Auto, external_url),
            (external_url, UpdateSource::Atomgit, external_url),
            (external_url, UpdateSource::Github, external_url),
        ];

        for (input, source, expected) in cases {
            assert_eq!(
                rewrite_download_url_for_source(input, source),
                expected,
                "rewrite mismatch for source={source:?} input={input}"
            );
        }
    }

    #[test]
    fn resolves_atomgit_manifest_url_from_latest_release_metadata() {
        let with_asset = br#"{
            "tag_name": "v2.5.0",
            "assets": [
                {"name": "latest.json", "browser_download_url": "https://atomgit.com/AnalyseDeCircuit/oxideterm/releases/download/v2.5.0/latest.json"}
            ]
        }"#;
        assert_eq!(
            atomgit_manifest_url_from_latest_release(with_asset).unwrap(),
            "https://atomgit.com/AnalyseDeCircuit/oxideterm/releases/download/v2.5.0/latest.json"
        );

        // Untrusted asset URLs must be ignored and fall back to the validated tag name.
        let untrusted_asset = br#"{
            "tag_name": "v2.5.1",
            "assets": [
                {"name": "latest.json", "browser_download_url": "https://evil.invalid/latest.json"}
            ]
        }"#;
        assert_eq!(
            atomgit_manifest_url_from_latest_release(untrusted_asset).unwrap(),
            "https://atomgit.com/AnalyseDeCircuit/oxideterm/releases/download/v2.5.1/latest.json"
        );

        let traversal_tag = br#"{"tag_name": "../v2.5.0", "assets": []}"#;
        assert!(atomgit_manifest_url_from_latest_release(traversal_tag).is_err());
    }
}
