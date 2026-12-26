// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, path::Path};

use crate::{
    SkillCatalogEntry, SkillDiagnostic, SkillDiagnosticKind, SkillDiscoveryOptions, SkillRecord,
    SkillRegistryError,
    discovery::discovery_roots,
    model::MAX_RESOURCE_BYTES,
    parser::{ParsedSkill, parse_skill_file, read_bounded},
};

#[derive(Clone, Debug, Default)]
pub struct SkillRegistry {
    skills: BTreeMap<String, SkillRecord>,
    diagnostics: Vec<SkillDiagnostic>,
}

impl SkillRegistry {
    pub fn discover(options: &SkillDiscoveryOptions) -> Self {
        let mut registry = Self::default();
        for root in discovery_roots(options) {
            let Ok(canonical_discovery_root) = std::fs::canonicalize(&root.path) else {
                continue;
            };
            let Ok(entries) = std::fs::read_dir(&root.path) else {
                continue;
            };
            for entry in entries.flatten() {
                let skill_path = entry.path().join("SKILL.md");
                if !skill_path.is_file() {
                    continue;
                }
                let canonical_path = match std::fs::canonicalize(&skill_path) {
                    Ok(path) => path,
                    Err(error) => {
                        registry.diagnostics.push(SkillDiagnostic {
                            path: skill_path,
                            kind: SkillDiagnosticKind::Unreadable,
                            message: error.to_string(),
                        });
                        continue;
                    }
                };
                if !canonical_path.starts_with(&canonical_discovery_root) {
                    registry.diagnostics.push(SkillDiagnostic {
                        path: skill_path,
                        kind: SkillDiagnosticKind::Invalid,
                        message: "skill symlink escapes its discovery root".to_string(),
                    });
                    continue;
                }
                match parse_skill_file(&canonical_path) {
                    Ok(parsed) => {
                        let canonical_root = canonical_path
                            .parent()
                            .expect("SKILL.md always has a parent")
                            .to_path_buf();
                        let enabled = !options.disabled_paths.contains(&canonical_path)
                            && !options.disabled_paths.contains(&canonical_root);
                        let record = SkillRecord {
                            id: parsed.name.clone(),
                            name: parsed.name,
                            description: parsed.description,
                            compatibility: parsed.compatibility,
                            scope: root.scope,
                            origin: root.origin,
                            skill_path: canonical_path,
                            root: canonical_root,
                            content_hash: parsed.content_hash,
                            enabled,
                            priority: root.priority,
                        };
                        registry.insert(record);
                    }
                    Err(error) => registry.diagnostics.push(SkillDiagnostic {
                        path: canonical_path,
                        kind: SkillDiagnosticKind::Invalid,
                        message: error.to_string(),
                    }),
                }
            }
        }
        registry
    }

    pub fn catalog(&self) -> Vec<SkillCatalogEntry> {
        self.skills
            .values()
            .filter(|skill| skill.enabled)
            .map(SkillCatalogEntry::from)
            .collect()
    }

    pub fn records(&self) -> impl Iterator<Item = &SkillRecord> {
        self.skills.values()
    }

    pub fn enabled_record(&self, id: &str) -> Option<&SkillRecord> {
        self.skills.get(id).filter(|skill| skill.enabled)
    }

    pub fn diagnostics(&self) -> &[SkillDiagnostic] {
        &self.diagnostics
    }

    pub fn load(&self, id: &str) -> Result<String, SkillRegistryError> {
        Ok(self.load_parsed(id)?.body)
    }

    fn load_parsed(&self, id: &str) -> Result<ParsedSkill, SkillRegistryError> {
        parse_skill_file(self.checked_path(id)?)
    }

    fn checked_path(&self, id: &str) -> Result<&Path, SkillRegistryError> {
        let record = self
            .enabled_record(id)
            .ok_or_else(|| SkillRegistryError::NotFound(id.to_string()))?;
        // Discovery admitted this canonical file, not a later redirection.
        let path =
            std::fs::canonicalize(&record.skill_path).map_err(|source| SkillRegistryError::Io {
                path: record.skill_path.clone(),
                source,
            })?;
        if path != record.skill_path {
            return Err(SkillRegistryError::ResourceOutsideRoot);
        }
        Ok(&record.skill_path)
    }

    /// Publish metadata from exactly the bytes returned to the conversation.
    pub fn load_current(&mut self, id: &str) -> Result<ParsedSkill, SkillRegistryError> {
        let parsed = self.load_parsed(id)?;
        let record = self.skills.get_mut(id).expect("enabled record just loaded");
        if record.content_hash != parsed.content_hash {
            record.content_hash.clone_from(&parsed.content_hash);
            record.description.clone_from(&parsed.description);
            record.compatibility.clone_from(&parsed.compatibility);
        }
        Ok(parsed)
    }

    pub fn version_matches(&self, id: &str, expected: &str) -> Result<bool, SkillRegistryError> {
        if !self
            .enabled_record(id)
            .is_some_and(|record| record.content_hash == expected)
        {
            return Ok(false);
        }
        crate::parser::current_version_matches(self.checked_path(id)?, expected)
    }

    pub fn read_resource(
        &self,
        id: &str,
        relative_path: &Path,
    ) -> Result<String, SkillRegistryError> {
        let skill = self
            .skills
            .get(id)
            .filter(|skill| skill.enabled)
            .ok_or_else(|| SkillRegistryError::NotFound(id.to_string()))?;
        let candidate =
            std::fs::canonicalize(skill.root.join(relative_path)).map_err(|source| {
                SkillRegistryError::Io {
                    path: skill.root.join(relative_path),
                    source,
                }
            })?;
        if !candidate.starts_with(&skill.root) || candidate == skill.skill_path {
            return Err(SkillRegistryError::ResourceOutsideRoot);
        }
        let bytes = read_bounded(&candidate, MAX_RESOURCE_BYTES)?;
        if bytes.len() > MAX_RESOURCE_BYTES {
            return Err(SkillRegistryError::ResourceTooLarge);
        }
        String::from_utf8(bytes).map_err(|_| SkillRegistryError::ResourceNotUtf8)
    }

    fn insert(&mut self, record: SkillRecord) {
        if let Some(existing) = self.skills.get(&record.id)
            && existing.priority >= record.priority
        {
            self.diagnostics.push(SkillDiagnostic {
                path: record.skill_path,
                kind: SkillDiagnosticKind::Shadowed,
                message: format!("shadowed by {}", existing.skill_path.display()),
            });
            return;
        }
        if let Some(shadowed) = self.skills.insert(record.id.clone(), record) {
            self.diagnostics.push(SkillDiagnostic {
                path: shadowed.skill_path,
                kind: SkillDiagnosticKind::Shadowed,
                message: "shadowed by a higher-priority skill".to_string(),
            });
        }
    }
}
