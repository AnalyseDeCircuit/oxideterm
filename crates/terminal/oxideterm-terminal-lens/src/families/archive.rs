use super::shared::{Statuses, listing, path, short};
use super::{Parser, session, table_rows};
use crate::parse::{entry, fields_with_tail, metadata, summary, text};
use crate::{
    KeyValueEntry, Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTable, LensTone,
    MAX_LENS_ROWS, ParsedCommand, SummaryBadge, TextSpan, resolve_path_target,
};
use LensTone::{Accent, Error, Info, Success};

const TAR: LensDescriptor = LensDescriptor {
    id: "archive.tar",
    title: "tar -t",
};
const UNZIP: LensDescriptor = LensDescriptor {
    id: "archive.unzip",
    title: "unzip -l",
};
const CHECKSUM: LensDescriptor = LensDescriptor {
    id: "archive.checksum",
    title: "Checksums",
};
const OPENSSL_CERT: LensDescriptor = LensDescriptor {
    id: "archive.openssl_cert",
    title: "openssl x509",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "archive",
    lenses: &[TAR, UNZIP, CHECKSUM, OPENSSL_CERT],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.program() {
        "tar" if lists_tar(cmd) => Some(table_rows(
            TAR,
            ["Permissions", "Owner", "Size", "Modified", "Path"],
            |s| s == "Size",
            tar,
        )),
        "unzip"
            if cmd.flags().any(|arg| {
                arg.strip_prefix('-')
                    .is_some_and(|s| s.contains('l') && s.chars().all(|c| "lqv".contains(c)))
            }) && !short(cmd, "xpfuZ") =>
        {
            Some(session(
                UNZIP,
                Zip {
                    table: LensTable::new(["Length", "Date", "Time", "Name"], |s| s == "Length"),
                    totals: Vec::new(),
                },
            ))
        }
        "sha256sum" | "shasum" | "md5sum" | "b2sum" => {
            let cwd = cwd.map(str::to_owned);
            if short(cmd, "c") || cmd.has_flag(&["--check"]) {
                Some(session(
                    CHECKSUM,
                    Verify {
                        cwd,
                        results: Statuses::default(),
                    },
                ))
            } else {
                Some(table_rows(
                    CHECKSUM,
                    ["Hash", "File"],
                    |_| false,
                    move |line| {
                        let (hash, name) = line.split_once(char::is_whitespace)?;
                        if !matches!(hash.len(), 32 | 40 | 56 | 64 | 96 | 128)
                            || !hash.bytes().all(|c| c.is_ascii_hexdigit())
                        {
                            return None;
                        }
                        let name = name.strip_prefix([' ', '*']).unwrap_or(name);
                        let span = TextSpan {
                            text: hash.into(),
                            tone: Accent,
                            mono: true,
                            ..TextSpan::default()
                        };
                        Some([LensCell::Spans(vec![span]), path(name, cwd.as_deref())])
                    },
                ))
            }
        }
        "openssl"
            if cmd.subcommand(&[]) == Some("x509")
                && cmd.has_flag(&[
                    "-text", "-noout", "-subject", "-issuer", "-dates", "-serial",
                ])
                && !cmd.has_flag(&[
                    "-signkey",
                    "-CA",
                    "-CAkey",
                    "-req",
                    "-new",
                    "-key",
                    "-x509toreq",
                ]) =>
        {
            Some(session(OPENSSL_CERT, Certificate::default()))
        }
        _ => None,
    }
}

fn lists_tar(cmd: &ParsedCommand) -> bool {
    let mut list = false;
    for (i, arg) in cmd.flags().enumerate() {
        if arg == "--list" {
            list = true;
        } else if arg.starts_with("--") {
            if matches!(
                arg,
                "--create"
                    | "--extract"
                    | "--get"
                    | "--append"
                    | "--update"
                    | "--delete"
                    | "--concatenate"
                    | "--catenate"
            ) {
                return false;
            }
        } else if arg.starts_with('-') || i == 0 {
            // A short -f may have the archive name attached.
            let options = if let Some(flags) = arg.strip_prefix('-') {
                flags.split('f').next().unwrap_or_default()
            } else if arg.chars().all(|c| c.is_ascii_alphabetic()) {
                arg
            } else {
                return false;
            };
            if options.contains(['c', 'x', 'r', 'u', 'A']) {
                return false;
            }
            list |= options.contains('t');
        }
    }
    list
}

fn tar(line: &str) -> Option<[LensCell; 5]> {
    if !listing(line) {
        return None;
    }
    let mode = line.split_whitespace().next()?;
    if mode.len() >= 10
        && mode.starts_with(['-', 'd', 'l', 'h', 'p', 'c', 'b'])
        && mode[1..].chars().all(|c| "rwxstST-+@".contains(c))
    {
        let fields = fields_with_tail(line, 6)?;
        if fields[1].parse::<u32>().is_ok() {
            // bsdtar prints links, user and group separately.
            let fields = fields_with_tail(line, 9)?;
            return Some([
                text(mode),
                LensCell::Text(format!("{}/{}", fields[2], fields[3])),
                text(fields[4]),
                LensCell::Text(fields[5..8].join(" ")),
                text(fields[8]),
            ]);
        }
        Some([
            text(mode),
            text(fields[1]),
            text(fields[2]),
            LensCell::Text(fields[3..5].join(" ")),
            text(fields[5]),
        ])
    } else {
        Some([text(""), text(""), text(""), text(""), text(line)])
    }
}

struct Zip {
    table: LensTable,
    totals: Vec<SummaryBadge>,
}

impl Parser for Zip {
    fn push(&mut self, line: &str) {
        if let Some(fields) = fields_with_tail(line, 4)
            && fields[0].parse::<u64>().is_ok()
        {
            if fields[1].contains('-') && fields[2].contains(':') && !fields[3].is_empty() {
                self.table.push_fields(&fields, |_, s| text(s));
            } else if matches!(fields[2], "files" | "file") && fields[1].parse::<u64>().is_ok() {
                self.totals = vec![
                    summary(format!("{} bytes", fields[0]), Info),
                    summary(format!("{} {}", fields[1], fields[2]), Info),
                ];
            }
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
    fn summary(&self) -> Vec<SummaryBadge> {
        self.totals.clone()
    }
}

struct Verify {
    cwd: Option<String>,
    results: Statuses,
}

impl Parser for Verify {
    fn push(&mut self, line: &str) {
        if let Some((file, status)) = line.rsplit_once(": ")
            && matches!(status, "OK" | "FAILED" | "FAILED open or read")
        {
            let target = resolve_path_target(file, self.cwd.as_deref(), None, None);
            self.results.add(
                None,
                status,
                if status == "OK" { Success } else { Error },
                file,
                target,
            );
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.results.node()
    }
}

#[derive(Default)]
struct Certificate {
    fields: Vec<KeyValueEntry>,
    next: Option<&'static str>,
    signature: bool,
}

impl Parser for Certificate {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() || self.fields.len() >= MAX_LENS_ROWS {
            return;
        }
        if let Some(key) = self.next.take() {
            self.fields.push(entry(key, line));
            return;
        }
        for (prefix, label) in [
            ("Subject:", "Subject"),
            ("subject=", "Subject"),
            ("Issuer:", "Issuer"),
            ("issuer=", "Issuer"),
            ("Serial Number:", "Serial"),
            ("serial=", "Serial"),
            ("Not Before:", "Not Before"),
            ("notBefore=", "Not Before"),
            ("Not After :", "Not After"),
            ("Not After:", "Not After"),
            ("notAfter=", "Not After"),
            ("Signature Algorithm:", "Signature Algorithm"),
            ("X509v3 Subject Alternative Name:", "SANs"),
        ] {
            if let Some(value) = line.strip_prefix(prefix) {
                if label == "Signature Algorithm" && std::mem::replace(&mut self.signature, true) {
                    return;
                }
                let value = value.trim();
                if value.is_empty() || (label == "SANs" && value == "critical") {
                    self.next = Some(label);
                } else {
                    self.fields.push(entry(label, value));
                }
                break;
            }
        }
    }
    fn body(&self) -> Option<LensNode> {
        metadata(self.fields.clone())
    }
}
