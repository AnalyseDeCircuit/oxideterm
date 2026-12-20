use super::*;
use std::path::PathBuf;

#[derive(Default)]
pub struct AiImportInput {
    pub paths: Vec<PathBuf>,
    pub pasted_text: Option<Zeroizing<String>>,
    pub passphrase: Option<Zeroizing<String>>,
    pub include_passwords: bool,
}

#[derive(Debug)]
pub struct AiImportLocalResult {
    pub preview: ConnectionImportPreview,
    pub staged_passwords: StagedImportPasswords,
    pub omitted_passwords: usize,
    pub resolved_via: AiImportResolutionMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiImportResolutionMode {
    LocalFastPath,
    LocalDecryptedAndMapped,
    AiMapped,
    AiDirectText,
    ClipboardJson,
}

#[derive(Serialize, Deserialize)]
pub struct ImportSkeleton {
    pub file_name: String,
    pub extension: Option<String>,
    pub byte_len: usize,
    pub is_binary: bool,
    pub magic_hex: String,
    pub detected_container: String,
    pub structure_summary: String,
    pub redacted_free_text: Option<String>,
}

pub struct AiImportPreparedPayload {
    pub skeleton: ImportSkeleton,
    pub(super) raw_bytes: Bytes,
    pub(super) aliases: HashMap<String, Zeroizing<String>>,
    pub file_name: String,
    pub include_passwords: bool,
}

impl std::fmt::Debug for AiImportPreparedPayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiImportPreparedPayload")
            .field("byte_len", &self.raw_bytes.len())
            .finish_non_exhaustive()
    }
}

pub enum AiImportInspection {
    Direct(AiImportLocalResult),
    NeedsPassword { file_name: String },
    NeedsAi(AiImportPreparedPayload),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecryptRecipe {
    pub format_name: Option<String>,
    pub kdf: RecipeKdf,
    pub salt: Option<RecipeValueSource>,
    #[serde(default)]
    pub nonce: Option<RecipeValueSource>,
    #[serde(default)]
    pub input_encoding: Option<RecipeEncoding>,
    pub ciphertext: RecipeValueSource,
    pub tag: Option<RecipeValueSource>,
    pub aad: Option<RecipeValueSource>,
    pub cipher: RecipeCipher,
    #[serde(default)]
    pub decompression: RecipeDecompression,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeKdf {
    Argon2i {
        memory_kib: u32,
        iterations: u32,
        parallelism: u32,
        key_len: usize,
    },
    Argon2d {
        memory_kib: u32,
        iterations: u32,
        parallelism: u32,
        key_len: usize,
    },
    Argon2id {
        memory_kib: u32,
        iterations: u32,
        parallelism: u32,
        key_len: usize,
    },
    Pbkdf2Sha256 {
        iterations: u32,
        key_len: usize,
    },
    Pbkdf2Sha1 {
        iterations: u32,
        key_len: usize,
    },
    Pbkdf2Sha512 {
        iterations: u32,
        key_len: usize,
    },
    Scrypt {
        log_n: u8,
        r: u32,
        p: u32,
        key_len: usize,
    },
    HkdfSha256 {
        info: String,
        key_len: usize,
    },
    Sha256,
    Sha512,
    Md5,
    EvpBytesToKeyMd5 {
        key_len: usize,
    },
    EvpBytesToKeySha256 {
        key_len: usize,
    },
    Blake2b {
        key_len: usize,
    },
    RawUtf8,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum RecipeCipher {
    Aes256Gcm,
    Aes128Gcm,
    #[serde(alias = "chacha20_poly1305")]
    ChaCha20Poly1305,
    #[serde(rename = "xchacha20_poly1305")]
    XChaCha20Poly1305,
    Aes256Cbc,
    Aes192Cbc,
    Aes128Cbc,
    Aes256Ctr,
    Aes192Ctr,
    Aes128Ctr,
    Aes256Ecb,
    Aes192Ecb,
    Aes128Ecb,
}

#[derive(Default, Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum RecipeDecompression {
    #[default]
    None,
    Gzip,
    Zlib,
    RawDeflate,
    ZipFirstText,
    TarGzFirstText,
    MsgPackToJson,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeValueSource {
    DerivedIv,
    JsonPath {
        path: String,
        encoding: RecipeEncoding,
    },
    BinarySlice {
        offset: isize,
        len: Option<usize>,
    },
    Literal {
        value: String,
        encoding: RecipeEncoding,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum RecipeEncoding {
    Utf8,
    Base64,
    Base64Url,
    Hex,
    Raw,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappingRecipe {
    pub format: MappingFormat,
    pub records_path: Option<String>,
    pub group_tree: Option<GroupTree>,
    pub group_lookup: Option<GroupLookup>,
    pub fields: MappingFields,
    #[serde(default)]
    pub password_decrypt: Option<DecryptRecipe>,
    pub default_protocol: Option<ImportedConnectionProtocol>,
    #[serde(default)]
    pub protocol_map: BTreeMap<String, ImportedConnectionProtocol>,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum MappingFormat {
    Json,
    Yaml,
    Xml,
    Ini,
    Csv,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupTree {
    pub children_field: String,
    pub items_field: String,
    pub group_name_field: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupLookup {
    pub group_id_field: String,
    pub groups_path: String,
    pub id_field: String,
    pub name_field: String,
    pub parent_id_field: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappingFields {
    pub name: Option<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub username: Option<String>,
    pub protocol: Option<String>,
    pub group: Option<String>,
    pub domain: Option<String>,
    pub initial_remote_path: Option<String>,
    pub key_path: Option<String>,
    pub tags: Option<String>,
    pub note: Option<String>,
    pub password: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiDirectImportEntry {
    pub name: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    pub username: Option<String>,
    pub protocol: Option<ImportedConnectionProtocol>,
    pub group: Option<String>,
    pub domain: Option<String>,
    pub initial_remote_path: Option<String>,
    pub password: Option<Zeroizing<String>>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum AiImportPlan {
    DecryptRecipe {
        recipe: DecryptRecipe,
        confidence_note: Option<String>,
    },
    MappingRecipe {
        recipe: MappingRecipe,
        confidence_note: Option<String>,
    },
    DirectEntries {
        entries: Vec<AiDirectImportEntry>,
        confidence_note: Option<String>,
    },
    NeedDocSearch {
        queries: Vec<String>,
        reason: String,
    },
    UnknownFormat {
        reason: String,
        missing_details: Vec<String>,
    },
}

#[derive(Debug, Clone, Eq, PartialEq, thiserror::Error)]
pub enum ClipboardAiImportError {
    #[error("Import exceeds size limit")]
    ExceedsSizeLimit,
    #[error("Expected connection JSON or CSV")]
    NotConnectionDocument,
    #[error("Malformed connection JSON")]
    MalformedJson,
    #[error("Expected a single connection JSON document")]
    MultipleJsonDocuments,
    #[error("Expected an array or a connections array with optional schema, format and version")]
    InvalidRootShape,
    #[error("The connections array is empty")]
    EmptyConnections,
    #[error("Invalid connection CSV")]
    InvalidCsv,
}

pub const EXTERNAL_AI_SCHEMA_DOC_URL: &str = "https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/docs/connection-import-schema.md";
pub const EXTERNAL_AI_PARSER_SOURCE_URL: &str = "https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/crates/connection/oxideterm-connections/src/connection_import/ai_import/clipboard.rs";

pub const EXTERNAL_AI_JSON_EXAMPLE: &str = r#"{
  "schema": "oxideterm-connections",
  "version": 1,
  "connections": [
    {
      "protocol": "ssh", "name": "Web server", "host": "web.example.invalid", "username": "deploy",
      "auth_type": "key", "key_path": "~/.ssh/id_ed25519",
      "group": "Production/Web", "tags": ["web", "production"], "note": "Primary site"
    },
    {
      "protocol": "ssh", "host": "app.invalid", "username": "ops", "password": "<local-password>",
      "proxy_chain": [
        {"host": "jump.invalid", "port": 2222, "username": "ops", "auth_type": "agent", "agent_forwarding": false}
      ]
    },
    {
      "protocol": "sftp", "host": "files.invalid", "username": "sync",
      "key_path": "~/.ssh/files", "initial_remote_path": "/srv/files"
    },
    {
      "protocol": "ftps", "host": "archive.invalid", "username": "backup",
      "password": "<local-password>", "initial_remote_path": "/archive"
    },
    {
      "protocol": "rdp", "host": "desk.invalid", "username": "alex",
      "domain": "LAB", "password": "<local-password>"
    },
    {
      "protocol": "vnc", "host": "screen.invalid", "password": "<local-password>"
    }
  ]
}"#;

pub fn build_external_ai_import_prompt(legal_notice: &str, include_passwords: bool) -> String {
    let policy = if include_passwords {
        r#"Only for local, offline conversion, include the optional "password" string if supplied."#
    } else {
        r#"Omit the optional "password" field from every entry."#
    };
    format!(
        r#"{legal_notice}

Convert the supplied connections to one OxideTerm JSON object. Return only JSON, without Markdown or commentary. Never invent records or missing values.
If you can browse the web, you may inspect OxideTerm's schema ({EXTERNAL_AI_SCHEMA_DOC_URL}) and parser source ({EXTERNAL_AI_PARSER_SOURCE_URL}). For unfamiliar source formats, inspect the source client's public repository source code or official documentation instead of guessing—never include any user connection data or secrets in web queries.

Privacy: Decrypt locally. For cloud conversion, replace login details with placeholders and restore them locally. Never send passwords, passphrases or private keys to cloud chat. {policy}

Fields:
- Require host (hostname or IP only). Keep username, port (integer 1–65535) and optional domain separate.
- Use ssh (default), sftp, ftp, ftps, rdp or vnc. FTP uses the FTPS fields with port 21. Skip unsupported protocols.
- Use password, key, certificate or agent for auth_type. Use cert_path for a certificate file and proxy_chain only for SSH.
- Use / for nested groups, a string array for tags and a file path for key_path. Omit unknown fields. Keep secrets out of metadata.

Example (format only; never copy placeholder passwords):
{EXTERNAL_AI_JSON_EXAMPLE}"#
    )
}
