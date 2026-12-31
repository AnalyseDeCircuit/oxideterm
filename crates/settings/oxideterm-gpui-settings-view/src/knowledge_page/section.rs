use gpui::{AnyElement, App, IntoElement, div};
use oxideterm_settings_model::SettingsSectionId;

use super::KnowledgeSettingsPage;

pub enum KnowledgeSection {
    Empty,
    Embedding,
}

impl KnowledgeSection {
    pub fn load(section: SettingsSectionId) -> Self {
        match section {
            SettingsSectionId::KnowledgeEmbeddingConfig => Self::Embedding,
            _ => Self::Empty,
        }
    }

    pub fn render(self, page: &KnowledgeSettingsPage<'_>, cx: &App) -> AnyElement {
        match self {
            Self::Empty => div().into_any_element(),
            Self::Embedding => page.knowledge_embedding_config_section(cx),
        }
    }
}
