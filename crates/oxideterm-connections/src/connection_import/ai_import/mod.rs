mod clipboard;
mod decrypt;
mod inspect;
mod mapping;
mod schema;
#[cfg(test)]
mod tests;

use super::*;
pub use clipboard::{parse_clipboard_ai_import, parse_clipboard_ai_import_detailed};
pub use decrypt::execute_decrypt_recipe;
pub use inspect::{inspect_ai_import_input, inspect_decrypted_bytes, redact_untrusted_text};
pub use mapping::{
    execute_mapping_recipe, execute_mapping_recipe_with_passphrase, preview_direct_ai_entries,
};
pub use schema::*;

const LIMIT: usize = 32 * 1024 * 1024;
const SOURCE: ConnectionImportSource = ConnectionImportSource::AiSmartImport;
type Error = ConnectionImportError;
type Bytes = Zeroizing<Vec<u8>>;

fn invalid(message: &'static str) -> Error {
    export::invalid(Path::new("import"), message)
}

fn bounded(reader: impl Read, limit: usize) -> Result<Bytes, Error> {
    let mut bytes = Bytes::default();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid("Cannot read import data"))?;
    if bytes.len() > limit {
        return Err(invalid("Import exceeds size limit"));
    }
    Ok(bytes)
}
