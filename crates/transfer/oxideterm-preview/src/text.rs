// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

pub fn is_likely_text_content(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.contains(&0) {
        return false;
    }
    let control = sample
        .iter()
        .filter(|&&byte| matches!(byte, 0x01..=0x08 | 0x0b..=0x0c | 0x0e..=0x1f | 0x7f))
        .count();
    if control as f64 / sample.len() as f64 > 0.10 {
        return false;
    }
    std::str::from_utf8(bytes).is_ok() || sample.iter().any(|byte| *byte >= 0x80)
}

pub fn generate_hex_dump(data: &[u8], offset: u64) -> String {
    use std::fmt::Write;

    let mut result = String::new();
    for (i, chunk) in data.chunks(16).enumerate() {
        let address = offset + (i * 16) as u64;
        let _ = write!(result, "{address:08X}  ");
        for (j, byte) in chunk.iter().enumerate() {
            if j == 8 {
                result.push(' ');
            }
            let _ = write!(result, "{byte:02X} ");
        }
        for j in chunk.len()..16 {
            if j == 8 {
                result.push(' ');
            }
            result.push_str("   ");
        }
        result.push_str(" |");
        for byte in chunk {
            result.push(if (0x20..0x7f).contains(byte) {
                *byte as char
            } else {
                '.'
            });
        }
        result.push_str("|\n");
    }
    result
}

pub fn extension_to_language(ext: &str) -> Option<String> {
    let language = match ext.to_ascii_lowercase().as_str() {
        // Mirrors Tauri's SFTP `extension_to_language` table so remote
        // preview badges and syntax highlighting do not drift by frontend.
        "sh" | "bash" | "zsh" | "fish" => "bash",
        "bashrc" | "bash_profile" | "bash_login" | "bash_logout" | "bash_aliases" => "bash",
        "zshrc" | "zprofile" | "zshenv" | "zlogin" | "zlogout" => "bash",
        "profile" | "cshrc" | "tcshrc" | "kshrc" => "bash",
        "conf" | "cfg" | "ini" | "properties" => "ini",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "json" | "jsonc" | "json5" => "json",
        "xml" | "svg" | "xsd" | "xsl" => "xml",
        "html" | "htm" | "xhtml" => "html",
        "rs" => "rust",
        "py" | "pyw" | "pyi" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "jsx" => "jsx",
        "tsx" => "tsx",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hxx" | "hh" => "cpp",
        "java" => "java",
        "go" => "go",
        "rb" | "rake" | "gemspec" => "ruby",
        "php" => "php",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "scala" | "sc" => "scala",
        "r" | "rmd" => "r",
        "lua" => "lua",
        "pl" | "pm" => "perl",
        "sql" => "sql",
        "md" | "markdown" => "markdown",
        "tex" | "latex" => "latex",
        "css" | "scss" | "sass" | "less" => "css",
        "graphql" | "gql" => "graphql",
        "dockerfile" => "docker",
        "makefile" | "mk" => "makefile",
        "cmake" => "cmake",
        "nginx" => "nginx",
        "diff" | "patch" => "diff",
        "log" => "log",
        "env" | "envrc" => "bash",
        "gitignore" | "dockerignore" => "gitignore",
        "editorconfig" => "ini",
        _ => return None,
    };
    Some(language.to_string())
}

pub fn detect_and_decode(bytes: &[u8]) -> (String, String, f32, bool) {
    let (text, encoding, confidence, bom, _) = detect_and_decode_with_hint(bytes, None);
    (text, encoding, confidence, bom)
}

/// Line-ending style retained while a decoded text file is edited with LF internally.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextLineEnding {
    #[default]
    Lf,
    CrLf,
    Cr,
}

/// Converts decoded text to the editor's LF representation and reports its source style.
pub fn normalize_text_line_endings(text: &str) -> (String, TextLineEnding) {
    let line_ending = detect_text_line_ending(text);
    // GPUI text buffers use LF internally; retaining CR would render it as a replacement glyph.
    let mut normalized = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\r') {
        normalized.push_str(before);
        normalized.push('\n');
        rest = after.strip_prefix('\n').unwrap_or(after);
    }
    normalized.push_str(rest);
    (normalized, line_ending)
}

/// Restores normalized editor text to the line-ending style detected when the file was opened.
pub fn restore_text_line_endings(text: &str, line_ending: TextLineEnding) -> String {
    match line_ending {
        TextLineEnding::Lf => text.to_string(),
        TextLineEnding::CrLf => text.replace('\n', "\r\n"),
        TextLineEnding::Cr => text.replace('\n', "\r"),
    }
}

pub fn detect_text_line_ending(text: &str) -> TextLineEnding {
    let bytes = text.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => return TextLineEnding::CrLf,
            b'\r' => return TextLineEnding::Cr,
            b'\n' => return TextLineEnding::Lf,
            _ => {}
        }
    }
    TextLineEnding::Lf
}

/// Expose decoding errors so editors can refuse lossy text while previews remain tolerant.
pub fn detect_and_decode_with_hint(
    bytes: &[u8],
    encoding_hint: Option<&str>,
) -> (String, String, f32, bool, bool) {
    let (has_bom, bom_encoding) = check_bom(bytes);
    if let Some(encoding) = bom_encoding {
        let (text, _, had_errors) = encoding.decode(bytes);
        return (
            text.into_owned(),
            encoding.name().to_string(),
            1.0,
            true,
            had_errors,
        );
    }

    if let Some(encoding) = encoding_hint.and_then(|hint| {
        let hint = hint.trim();
        (!hint.is_empty())
            .then(|| encoding_rs::Encoding::for_label(hint.as_bytes()))
            .flatten()
    }) {
        let (text, _, had_errors) = encoding.decode(bytes);
        return (
            text.into_owned(),
            encoding.name().to_string(),
            if had_errors { 0.76 } else { 0.95 },
            has_bom,
            had_errors,
        );
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        return (text.to_owned(), "UTF-8".into(), 1.0, false, false);
    }

    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(bytes, true);
    let encoding = detector.guess(None, true);
    let confidence = if encoding == encoding_rs::UTF_8 {
        if std::str::from_utf8(bytes).is_ok() {
            1.0
        } else {
            0.8
        }
    } else {
        0.7
    };
    let (text, _, had_errors) = encoding.decode(bytes);
    (
        text.into_owned(),
        encoding.name().to_string(),
        if had_errors {
            confidence * 0.8
        } else {
            confidence
        },
        has_bom,
        had_errors,
    )
}

fn check_bom(bytes: &[u8]) -> (bool, Option<&'static encoding_rs::Encoding>) {
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        return (true, Some(encoding_rs::UTF_8));
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return (true, Some(encoding_rs::UTF_16BE));
    }
    if bytes.starts_with(&[0xff, 0xfe]) {
        return (true, Some(encoding_rs::UTF_16LE));
    }
    (false, None)
}

/// Reject unrepresentable text instead of substituting numeric character references.
pub fn encode_preview_bytes(
    text: &str,
    label: &str,
    bom: bool,
) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};
    let encoding = Encoding::for_label(label.as_bytes())?;
    let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(text.len()));
    if encoding == UTF_16LE || encoding == UTF_16BE {
        let little = encoding == UTF_16LE;
        for unit in bom.then_some(0xfeff).into_iter().chain(text.encode_utf16()) {
            let pair = if little {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            };
            bytes.extend_from_slice(&pair);
        }
    } else {
        if bom && encoding == UTF_8 {
            bytes.extend_from_slice(&[239, 187, 191]);
        }
        let (encoded, actual, errors) = encoding.encode(text);
        if errors || actual != encoding {
            return None;
        }
        bytes.extend_from_slice(&encoded);
    }
    Some(bytes)
}

pub fn encode_to_encoding(text: &str, encoding_name: &str) -> Vec<u8> {
    let encoding =
        encoding_rs::Encoding::for_label(encoding_name.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    if encoding == encoding_rs::UTF_8 {
        return text.as_bytes().to_vec();
    }
    let (encoded, _, _) = encoding.encode(text);
    encoded.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_saves_preserve_byte_order_bom_and_reject_loss() {
        for (label, expected) in [
            ("UTF-16BE", &[254, 255, 0, 65, 78, 45][..]),
            ("UTF-16LE", &[255, 254, 65, 0, 45, 78]),
            ("UTF-8", &[239, 187, 191, 65, 228, 184, 173]),
        ] {
            assert_eq!(
                encode_preview_bytes("A中", label, true).unwrap().as_slice(),
                expected
            );
        }
        assert!(encode_preview_bytes("🦀", "gbk", false).is_none());
    }

    #[test]
    fn encoding_hint_takes_precedence_without_bom() {
        let (encoded, _, _) = encoding_rs::GBK.encode("中文");
        let (decoded, encoding, confidence, has_bom, had_errors) =
            detect_and_decode_with_hint(&encoded, Some("gbk"));

        assert_eq!(decoded, "中文");
        assert_eq!(encoding, "GBK");
        assert!(confidence > 0.9);
        assert!(!has_bom);
        assert!(!had_errors);
    }

    #[test]
    fn text_line_endings_are_normalized_and_restored() {
        // Each supported legacy line ending must round-trip through the editing form.
        let cases = [
            (
                "model = \"gpt-5.4\"\r\nreasoning = \"high\"\r\n",
                "model = \"gpt-5.4\"\nreasoning = \"high\"\n",
                TextLineEnding::CrLf,
            ),
            ("first\rsecond\r", "first\nsecond\n", TextLineEnding::Cr),
        ];

        for (source, expected, line_ending) in cases {
            let (normalized, detected) = normalize_text_line_endings(source);
            assert_eq!(normalized, expected);
            assert_eq!(detected, line_ending);
            assert_eq!(restore_text_line_endings(&normalized, detected), source);
        }
    }
}
