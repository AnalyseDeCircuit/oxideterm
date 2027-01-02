// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, Weak},
};

use oxideterm_editor_core::{BufferOffset, TextRange};
use tree_sitter::{Language, Parser, Query, Tree};

use crate::{
    BracketPair, FoldRange, HighlightSpan, LanguageId, SyntaxChange, SyntaxEdit, SyntaxError,
    brackets, folding, highlight, indent,
};

pub struct SyntaxSession {
    pub(crate) language_id: LanguageId,
    language: Language,
    pub(crate) parser: Parser,
    pub(crate) queries: Arc<LanguageQueries>,
    pub(crate) tree: Tree,
    pub(crate) cache_owner: Arc<()>,
    pub(crate) revision: u64,
    pub(crate) injections: Vec<crate::injections::InjectionSyntax>,
    pub(crate) embedded_grammars: Option<Arc<crate::markdown_embed::EmbeddedGrammars>>,
    pub(crate) markdown_cache: Mutex<crate::markdown_embed::MarkdownEmbeddedCache>,
}

impl SyntaxSession {
    pub fn parse(
        language_id: LanguageId,
        source: &(impl crate::TextSource + ?Sized),
    ) -> Result<Self, SyntaxError> {
        Self::parse_controlled(language_id, source, None)
    }

    pub fn parse_controlled(
        language_id: LanguageId,
        source: &(impl crate::TextSource + ?Sized),
        work: Option<&crate::SyntaxWork>,
    ) -> Result<Self, SyntaxError> {
        crate::work::checkpoint(work)?;
        let language = language_id.tree_sitter_language()?;
        let mut parser = Parser::new();
        parser.set_language(&language)?;
        let queries = LanguageQueries::shared(&language_id, &language)?;
        let tree = crate::work::parse(&mut parser, source, None, work)?;

        Ok(Self {
            language_id,
            language,
            parser,
            queries,
            tree,
            cache_owner: Arc::new(()),
            revision: 0,
            injections: Vec::new(),
            embedded_grammars: None,
            markdown_cache: Mutex::default(),
        })
    }

    /// Configures the installed plugin grammar map used for Markdown embedded highlighting.
    /// Changing the map clears cached embedded parsers and invalidates downstream highlight caches.
    pub fn set_embedded_grammars(
        &mut self,
        grammars: Option<Arc<crate::markdown_embed::EmbeddedGrammars>>,
    ) {
        let same = match (&self.embedded_grammars, &grammars) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.embedded_grammars = grammars;
        self.markdown_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.cache_owner = Arc::new(());
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn language_id(&self) -> LanguageId {
        self.language_id.clone()
    }

    pub fn parse_plugin(
        grammar: &crate::PluginGrammar,
        source: &(impl crate::TextSource + ?Sized),
        work: Option<&crate::SyntaxWork>,
    ) -> Result<Self, SyntaxError> {
        Self::parse_plugin_in_ranges(grammar, source, &[], work)
    }

    pub(crate) fn parse_plugin_in_ranges(
        grammar: &crate::PluginGrammar,
        source: &(impl crate::TextSource + ?Sized),
        ranges: &[tree_sitter::Range],
        work: Option<&crate::SyntaxWork>,
    ) -> Result<Self, SyntaxError> {
        crate::work::checkpoint(work)?;
        let (mut parser, language, queries) = grammar.parser()?;
        parser
            .set_included_ranges(ranges)
            .map_err(|error| SyntaxError::Plugin(error.to_string()))?;
        crate::work::checkpoint(work)?;
        let tree = crate::work::parse(&mut parser, source, None, work)?;
        let mut session = Self {
            language_id: grammar.source.language.clone(),
            language,
            parser,
            queries,
            tree,
            cache_owner: Arc::new(()),
            revision: 0,
            injections: Vec::new(),
            embedded_grammars: None,
            markdown_cache: Mutex::default(),
        };
        session.refresh_injections(source, None, work)?;
        Ok(session)
    }

    pub fn root_has_error(&self) -> bool {
        self.tree.root_node().has_error()
    }

    pub fn apply_edit(
        &mut self,
        source_after: &(impl crate::TextSource + ?Sized),
        edit: SyntaxEdit,
    ) -> Result<SyntaxChange, SyntaxError> {
        self.apply_edit_controlled(source_after, edit, None)
    }

    /// On cancellation, discard the session or fully reparse before reuse.
    pub fn apply_edit_controlled(
        &mut self,
        source_after: &(impl crate::TextSource + ?Sized),
        edit: SyntaxEdit,
        work: Option<&crate::SyntaxWork>,
    ) -> Result<SyntaxChange, SyntaxError> {
        crate::work::checkpoint(work)?;
        // tree-sitter incremental parsing requires the old tree to be edited
        // with the same byte/point delta before it is passed back as a hint.
        self.tree.edit(&edit.as_input_edit());
        let tree = crate::work::parse(&mut self.parser, source_after, Some(&self.tree), work)?;
        let old_tree = std::mem::replace(&mut self.tree, tree);
        self.revision += 1;
        let change = SyntaxChange {
            edit,
            owner: self.cache_owner.clone(),
            revision: self.revision,
            structural_ranges: Default::default(),
            old_tree,
            new_tree: self.tree.clone(),
        };
        self.refresh_injections(source_after, Some(&change), work)?;
        Ok(change)
    }

    pub fn reparse(
        &mut self,
        source: &(impl crate::TextSource + ?Sized),
    ) -> Result<(), SyntaxError> {
        self.reparse_controlled(source, None)
    }

    pub(crate) fn reparse_controlled(
        &mut self,
        source: &(impl crate::TextSource + ?Sized),
        work: Option<&crate::SyntaxWork>,
    ) -> Result<(), SyntaxError> {
        self.cache_owner = Arc::new(());
        self.revision = 0;
        self.parser.set_language(&self.language)?;
        self.tree = crate::work::parse(&mut self.parser, source, None, work)?;
        self.refresh_injections(source, None, work)?;
        Ok(())
    }

    pub fn highlight_spans(
        &self,
        source: &(impl crate::TextSource + ?Sized),
    ) -> Vec<HighlightSpan> {
        self.highlight_spans_in_range(
            source,
            TextRange::new(BufferOffset(0), BufferOffset(source.len())),
        )
    }

    /// Return full, absolute spans intersecting a half-open byte range, without
    /// clipping captures that cross its edges. Source must match this session's tree.
    pub fn highlight_spans_in_range(
        &self,
        source: &(impl crate::TextSource + ?Sized),
        range: TextRange,
    ) -> Vec<HighlightSpan> {
        self.highlights_controlled(source, range, None)
            .expect("uncontrolled highlight queries cannot be cancelled")
    }

    pub fn highlights_controlled(
        &self,
        source: &(impl crate::TextSource + ?Sized),
        range: TextRange,
        work: Option<&crate::SyntaxWork>,
    ) -> Result<Vec<HighlightSpan>, SyntaxError> {
        let mut spans = highlight::highlight_spans(
            &self.language_id,
            &self.tree,
            &self.queries.highlight,
            self.queries.markdown_inline.as_ref(),
            self.embedded_grammars.as_deref(),
            &self.markdown_cache,
            source,
            range.start.0..range.end.0,
            work,
        )?;
        if self.injections.is_empty() {
            return Ok(spans);
        }
        for injection in &self.injections {
            spans = injection.overlay_highlights(source, range, spans, work)?;
        }
        Ok(highlight::normalize_highlight_spans(spans))
    }

    pub fn bracket_pairs(&self, source: &(impl crate::TextSource + ?Sized)) -> Vec<BracketPair> {
        brackets::bracket_pairs(source)
    }

    pub fn bracket_index_controlled(
        &self,
        source: &(impl crate::TextSource + ?Sized),
        work: Option<&crate::SyntaxWork>,
    ) -> Result<crate::BracketIndex, SyntaxError> {
        crate::BracketIndex::new(self.brackets_controlled(source, work)?, work)
    }

    pub fn brackets_controlled(
        &self,
        source: &(impl crate::TextSource + ?Sized),
        work: Option<&crate::SyntaxWork>,
    ) -> Result<Vec<BracketPair>, SyntaxError> {
        brackets::bracket_pairs_controlled(source, work)
    }

    pub fn fold_ranges(&self) -> Vec<FoldRange> {
        folding::fold_ranges(self.tree.root_node())
    }

    pub fn indent_guides(
        &self,
        source: &(impl crate::TextSource + ?Sized),
        tab_size: usize,
    ) -> Vec<crate::IndentGuide> {
        indent::indent_guides(self.tree.root_node(), source, tab_size)
    }
}

/// Queries are immutable language data; parsers, trees and cursors stay per document.
pub(crate) struct LanguageQueries {
    pub(crate) highlight: Query,
    markdown_inline: Option<Query>,
    pub(crate) injections: Vec<crate::injections::PluginInjection>,
}

impl LanguageQueries {
    pub(crate) fn for_plugin(language: &Language, highlights: &str) -> Result<Self, SyntaxError> {
        Ok(Self {
            highlight: Query::new(language, highlights)?,
            markdown_inline: None,
            injections: Vec::new(),
        })
    }
    pub(crate) fn shared(
        language_id: &LanguageId,
        language: &Language,
    ) -> Result<Arc<Self>, SyntaxError> {
        static QUERIES: OnceLock<Mutex<HashMap<LanguageId, Weak<LanguageQueries>>>> =
            OnceLock::new();
        let mut queries = QUERIES
            .get_or_init(Mutex::default)
            .lock()
            .expect("language query cache poisoned");
        if let Some(existing) = queries.get(language_id).and_then(Weak::upgrade) {
            return Ok(existing);
        }
        let highlight = Query::new(language, language_id.highlight_query())?;
        let markdown_inline = if language_id == &LanguageId::Markdown {
            let language: Language = tree_sitter_md::INLINE_LANGUAGE.into();
            Some(Query::new(
                &language,
                tree_sitter_md::HIGHLIGHT_QUERY_INLINE,
            )?)
        } else {
            None
        };
        let compiled = Arc::new(Self {
            highlight,
            markdown_inline,
            injections: Vec::new(),
        });
        // Idle languages retain only a weak entry; closing the last document
        // releases the compiled queries along with its syntax state.
        queries.insert(language_id.clone(), Arc::downgrade(&compiled));
        Ok(compiled)
    }
}
