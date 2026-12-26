// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{LanguageId, SyntaxError, session::LanguageQueries};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};
use tree_sitter::{Language, Parser, WasmStore, wasmtime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginGrammarSource {
    pub language: LanguageId,
    pub grammar_name: String,
    pub parser: PathBuf,
    pub highlights: PathBuf,
    pub parser_sha256: String,
    pub highlights_sha256: String,
    pub injections: Vec<PluginGrammarInjectionSource>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginGrammarInjectionSource {
    pub query: PathBuf,
    pub query_sha256: String,
    pub grammar: Box<PluginGrammarSource>,
}

/// One immutable plugin revision; document parsers keep their own execution stores.
pub struct PluginGrammar {
    pub(crate) source: PluginGrammarSource,
    loaded: OnceLock<Result<LoadedGrammar, String>>,
}

struct LoadedGrammar {
    engine: wasmtime::Engine,
    language: Language,
    queries: Arc<LanguageQueries>,
    _loader: Mutex<WasmStore>,
}

impl PluginGrammar {
    pub fn new(source: PluginGrammarSource) -> Self {
        Self {
            source,
            loaded: OnceLock::new(),
        }
    }

    pub fn failed(&self) -> bool {
        self.loaded.get().is_some_and(|loaded| match loaded {
            Err(_) => true,
            Ok(grammar) => grammar
                .queries
                .injections
                .iter()
                .any(|injection| injection.grammar.failed()),
        })
    }

    pub fn source(&self) -> &PluginGrammarSource {
        &self.source
    }

    pub(crate) fn parser(&self) -> Result<(Parser, Language, Arc<LanguageQueries>), SyntaxError> {
        let loaded = self
            .loaded
            .get_or_init(|| self.load())
            .as_ref()
            .map_err(|error| SyntaxError::Plugin(error.clone()))?;
        let store = WasmStore::new(&loaded.engine)
            .map_err(|error| SyntaxError::Plugin(error.to_string()))?;
        let mut parser = Parser::new();
        parser.set_wasm_store(store)?;
        parser.set_language(&loaded.language)?;
        Ok((parser, loaded.language.clone(), loaded.queries.clone()))
    }

    fn load(&self) -> Result<LoadedGrammar, String> {
        let name = &self.source.grammar_name;
        let wasm = read_verified(
            &self.source.parser,
            &self.source.parser_sha256,
            16 * 1024 * 1024,
        )?;
        let highlights = String::from_utf8(read_verified(
            &self.source.highlights,
            &self.source.highlights_sha256,
            1024 * 1024,
        )?)
        .map_err(|_| "Highlight query is not UTF-8")?;
        let engine = wasmtime::Engine::default();
        let mut loader = WasmStore::new(&engine).map_err(|error| error.to_string())?;
        // Grammar IDs such as c-sharp export C symbols using underscores.
        let language = loader
            .load_language(&name.replace('-', "_"), &wasm)
            .map_err(|error| error.to_string())?;
        let mut queries = LanguageQueries::for_plugin(&language, &highlights)
            .map_err(|error| error.to_string())?;
        for injection in &self.source.injections {
            let query = String::from_utf8(read_verified(
                &injection.query,
                &injection.query_sha256,
                1024 * 1024,
            )?)
            .map_err(|_| "Injection query is not UTF-8")?;
            // Text predicates can change captures even when the parse tree does not.
            let structural_only = !query.contains('#');
            let query =
                tree_sitter::Query::new(&language, &query).map_err(|error| error.to_string())?;
            if !query.capture_names().contains(&"injection.content") {
                return Err("Injection query must capture injection.content".into());
            }
            queries.injections.push(crate::injections::PluginInjection {
                structural_only,
                query,
                grammar: Arc::new(PluginGrammar::new(*injection.grammar.clone())),
            });
        }
        let queries = Arc::new(queries);
        Ok(LoadedGrammar {
            engine,
            language,
            queries,
            _loader: Mutex::new(loader),
        })
    }
}

fn read_verified(path: &std::path::Path, checksum: &str, maximum: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|error| error.to_string())?
        .take(maximum + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > maximum {
        return Err("Language asset exceeds its size limit".into());
    }
    if format!("{:x}", Sha256::digest(&bytes)) != checksum {
        return Err("Language asset checksum mismatch".into());
    }
    Ok(bytes)
}
