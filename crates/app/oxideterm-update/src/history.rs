// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_settings::UpdateSource;
use reqwest::header::{ACCEPT, LINK};
use serde::Deserialize;

use crate::{NativeUpdateClient, NativeUpdateError};

pub const GITHUB_RELEASES_API_URL: &str =
    "https://api.github.com/repos/AnalyseDeCircuit/oxideterm/releases";
pub const GITHUB_RELEASE_TAG_PREFIX: &str =
    "https://github.com/AnalyseDeCircuit/oxideterm/releases/tag/";
pub const ATOMGIT_RELEASES_API_URL: &str =
    "https://api.atomgit.com/api/v5/repos/AnalyseDeCircuit/oxideterm/releases";
pub const ATOMGIT_RELEASE_TAG_PREFIX: &str =
    "https://atomgit.com/AnalyseDeCircuit/oxideterm/releases/tag/";
pub const DEFAULT_RELEASE_HISTORY_PAGE_SIZE: u32 = 20;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseHistoryEntry {
    pub tag_name: String,
    pub version: String,
    pub name: String,
    pub body: String,
    pub prerelease: bool,
    pub published_date: Option<String>,
    pub html_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseHistoryPage {
    pub source: UpdateSource,
    pub page: u32,
    pub per_page: u32,
    pub entries: Vec<ReleaseHistoryEntry>,
    pub has_more: bool,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    published_at: Option<String>,
    created_at: Option<String>,
    html_url: Option<String>,
}

impl NativeUpdateClient {
    pub async fn fetch_release_history(
        &self,
        source: UpdateSource,
        page: u32,
        per_page: u32,
    ) -> Result<ReleaseHistoryPage, NativeUpdateError> {
        match source {
            UpdateSource::Github | UpdateSource::Atomgit => {
                self.fetch_release_history_from_source(source, page, per_page)
                    .await
            }
            UpdateSource::Auto => {
                match self
                    .fetch_release_history_from_source(UpdateSource::Github, page, per_page)
                    .await
                {
                    Ok(history_page) => Ok(history_page),
                    Err(primary_error) if is_fallback_eligible_history_error(&primary_error) => {
                        tracing::warn!(
                            page,
                            error = %primary_error,
                            "GitHub release history unreachable in Auto mode; falling back to AtomGit"
                        );
                        match self
                            .fetch_release_history_from_source(
                                UpdateSource::Atomgit,
                                page,
                                per_page,
                            )
                            .await
                        {
                            Ok(history_page) => Ok(history_page),
                            Err(fallback_error) => Err(NativeUpdateError::Network(format!(
                                "GitHub: {primary_error}; AtomGit: {fallback_error}"
                            ))),
                        }
                    }
                    Err(primary_error) => Err(primary_error),
                }
            }
        }
    }

    async fn fetch_release_history_from_source(
        &self,
        source: UpdateSource,
        page: u32,
        per_page: u32,
    ) -> Result<ReleaseHistoryPage, NativeUpdateError> {
        let page = page.max(1);
        let per_page = per_page.clamp(1, 50);
        let (url, accept) = match source {
            UpdateSource::Auto | UpdateSource::Github => (
                format!("{GITHUB_RELEASES_API_URL}?per_page={per_page}&page={page}"),
                "application/vnd.github+json",
            ),
            UpdateSource::Atomgit => (
                format!("{ATOMGIT_RELEASES_API_URL}?page={page}&per_page={per_page}"),
                "application/json",
            ),
        };
        let response = self
            .http
            .get(&url)
            .header(ACCEPT, accept)
            .send()
            .await
            .map_err(|error| {
                tracing::warn!(
                    source = ?source,
                    page,
                    error = %error,
                    "Release history request failed"
                );
                NativeUpdateError::ReleaseHistoryFetch(error)
            })?;
        let status = response.status();
        if !status.is_success() {
            tracing::warn!(
                source = ?source,
                page,
                status = status.as_u16(),
                "Release history endpoint returned non-success status"
            );
            return Err(NativeUpdateError::ReleaseHistoryStatus { status, url });
        }
        let links = response
            .headers()
            .get_all(LINK)
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        let bytes = response.bytes().await.map_err(|error| {
            tracing::warn!(
                source = ?source,
                page,
                error = %error,
                "Failed to read release history response body"
            );
            NativeUpdateError::ReleaseHistoryFetch(error)
        })?;
        parse_release_history_page(
            source,
            page,
            per_page,
            &bytes,
            links.iter().map(|link| link.to_str().unwrap_or_default()),
        )
        .map_err(|error| {
            tracing::warn!(
                source = ?source,
                page,
                error = %error,
                "Failed to parse release history JSON"
            );
            NativeUpdateError::ReleaseHistoryJson(error)
        })
    }
}

fn is_fallback_eligible_history_error(error: &NativeUpdateError) -> bool {
    match error {
        NativeUpdateError::ReleaseHistoryFetch(_) => true,
        NativeUpdateError::ReleaseHistoryStatus { status, .. } => {
            status.is_server_error()
                || *status == reqwest::StatusCode::REQUEST_TIMEOUT
                || *status == reqwest::StatusCode::TOO_MANY_REQUESTS
        }
        _ => false,
    }
}

fn parse_release_history_page<'a>(
    source: UpdateSource,
    page: u32,
    per_page: u32,
    bytes: &[u8],
    links: impl IntoIterator<Item = &'a str>,
) -> Result<ReleaseHistoryPage, serde_json::Error> {
    let raw: Vec<RawRelease> = serde_json::from_slice(bytes)?;
    let mut links = links.into_iter().peekable();
    // Pagination counts filtered releases too; an explicit Link header takes precedence.
    let has_more = if links.peek().is_some() {
        links.any(|header| {
            header.split(',').any(|link| {
                link.rsplit_once('>').is_some_and(|(_, params)| {
                    params
                        .split(';')
                        .any(|param| param.trim() == r#"rel="next""#)
                })
            })
        })
    } else {
        raw.len() >= per_page as usize
    };
    let prefix = match source {
        UpdateSource::Auto | UpdateSource::Github => GITHUB_RELEASE_TAG_PREFIX,
        UpdateSource::Atomgit => ATOMGIT_RELEASE_TAG_PREFIX,
    };
    let entries = raw
        .into_iter()
        .filter_map(|release| {
            let tag = &release.tag_name;
            let version = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
            if release.draft
                || !version.as_bytes().first().is_some_and(u8::is_ascii_digit)
                || tag.contains(['/', '\\', '?', '#'])
                || tag.contains("..")
                || tag.chars().any(|ch| ch.is_whitespace() || ch.is_control())
            {
                return None;
            }
            let name = release.name.as_deref().unwrap_or_default().trim();
            let published_date = release
                .published_at
                .as_deref()
                .and_then(date_prefix)
                .or_else(|| release.created_at.as_deref().and_then(date_prefix));
            let html_url = release
                .html_url
                .filter(|url| url.starts_with(prefix))
                .unwrap_or_else(|| format!("{prefix}{tag}"));
            Some(ReleaseHistoryEntry {
                version: version.to_owned(),
                name: if name.is_empty() {
                    tag.clone()
                } else {
                    name.to_owned()
                },
                tag_name: release.tag_name,
                body: release
                    .body
                    .as_deref()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                prerelease: release.prerelease,
                published_date: published_date.map(str::to_owned),
                html_url,
            })
        })
        .collect();
    Ok(ReleaseHistoryPage {
        source,
        page,
        per_page,
        entries,
        has_more,
    })
}

fn date_prefix(timestamp: &str) -> Option<&str> {
    let date = timestamp.as_bytes().get(..10)?;
    date.iter()
        .enumerate()
        .all(|(i, &byte)| match i {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
        .then(|| &timestamp[..10])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_history_keeps_versioned_releases_and_rewrites_untrusted_links() {
        let json = br#"[
            {"tag_name":"v2.5.0","name":"  Stable release ","body":"\n## Changes\n",
             "published_at":"2026-12-02T18:00:00Z","created_at":"2026-11-30T00:00:00Z",
             "html_url":"https://github.com/AnalyseDeCircuit/oxideterm/releases/tag/v2.5.0#notes"},
            {"tag_name":"V2.6.0-beta.1","name":" ","body":null,"prerelease":true,
             "published_at":"2026/12/03","created_at":"2026-12-01T00:00:00Z",
             "html_url":"https://github.com.example.invalid/AnalyseDeCircuit/oxideterm/releases/tag/V2.6.0-beta.1"},
            {"tag_name":"v2.7.0","draft":true},
            {"tag_name":"updater-beta"},
            {"tag_name":"v2.5..0"},
            {"tag_name":"v2/5"},
            {"tag_name":"v2\\5"},
            {"tag_name":"v2?5"},
            {"tag_name":"v2#5"},
            {"tag_name":"v2 5"},
            {"tag_name":""}
        ]"#;
        let page = parse_release_history_page(UpdateSource::Github, 1, 20, json, []).unwrap();
        assert_eq!(
            page.entries,
            [
                ReleaseHistoryEntry {
                    tag_name: "v2.5.0".into(),
                    version: "2.5.0".into(),
                    name: "Stable release".into(),
                    body: "## Changes".into(),
                    prerelease: false,
                    published_date: Some("2026-12-02".into()),
                    html_url:
                        "https://github.com/AnalyseDeCircuit/oxideterm/releases/tag/v2.5.0#notes"
                            .into(),
                },
                ReleaseHistoryEntry {
                    tag_name: "V2.6.0-beta.1".into(),
                    version: "2.6.0-beta.1".into(),
                    name: "V2.6.0-beta.1".into(),
                    body: String::new(),
                    prerelease: true,
                    published_date: Some("2026-12-01".into()),
                    html_url:
                        "https://github.com/AnalyseDeCircuit/oxideterm/releases/tag/V2.6.0-beta.1"
                            .into(),
                },
            ]
        );
    }

    #[test]
    fn github_history_uses_link_relations_over_page_length() {
        let cases = [
            (
                r#"<https://example.invalid/?page=1>; rel="prev", <https://example.invalid/?page=3>; rel="next""#,
                20,
                true,
            ),
            (
                r#"<https://example.invalid/?page=1>; rel="prev", <https://example.invalid/?page=2>; rel="last""#,
                1,
                false,
            ),
        ];
        for (link, per_page, expected) in cases {
            let page = parse_release_history_page(
                UpdateSource::Github,
                2,
                per_page,
                br#"[{"tag_name":"v2.5.0"}]"#,
                [link],
            )
            .unwrap();
            assert_eq!(page.has_more, expected, "{link}");
        }
    }

    #[test]
    fn atomgit_history_uses_raw_page_size_and_builds_missing_release_metadata() {
        let json = br#"[
            {"tag_name":"2.5.0","name":"OxideTerm 2.5.0","body":"Changes",
             "prerelease":false,"created_at":"2026-12-02T10:00:00+08:00"},
            {"tag_name":"updater-beta","name":"Beta channel manifest","prerelease":true}
        ]"#;
        for (per_page, has_more) in [(2, true), (3, false)] {
            assert_eq!(
                parse_release_history_page(UpdateSource::Atomgit, 3, per_page, json, []).unwrap(),
                ReleaseHistoryPage {
                    source: UpdateSource::Atomgit,
                    page: 3,
                    per_page,
                    entries: vec![ReleaseHistoryEntry {
                        tag_name: "2.5.0".into(),
                        version: "2.5.0".into(),
                        name: "OxideTerm 2.5.0".into(),
                        body: "Changes".into(),
                        prerelease: false,
                        published_date: Some("2026-12-02".into()),
                        html_url:
                            "https://atomgit.com/AnalyseDeCircuit/oxideterm/releases/tag/2.5.0"
                                .into(),
                    }],
                    has_more,
                }
            );
        }
    }
}
