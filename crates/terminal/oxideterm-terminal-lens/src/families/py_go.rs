use super::shared::{Diagnostics, Results, coordinates, location, result_tone};
use super::{Parser, rows, session};
use crate::parse::{fields_with_tail, text};
use crate::{Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTable, ParsedCommand};

const PY_PYTEST: LensDescriptor = LensDescriptor {
    id: "py.pytest",
    title: "pytest",
};
const PY_PIP_LIST: LensDescriptor = LensDescriptor {
    id: "py.pip_list",
    title: "pip list",
};
const PY_LINT: LensDescriptor = LensDescriptor {
    id: "py.lint",
    title: "Python diagnostics",
};
const GO_TEST: LensDescriptor = LensDescriptor {
    id: "go.test",
    title: "go test",
};
const GO_LIST: LensDescriptor = LensDescriptor {
    id: "go.list",
    title: "go list -m",
};
const PYRIGHT: LensDescriptor = LensDescriptor {
    id: "py.pyright",
    title: "Pyright",
};
const GO_BUILD: LensDescriptor = LensDescriptor {
    id: "go.build",
    title: "Go diagnostics",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "py_go",
    lenses: &[
        PY_PYTEST,
        PY_PIP_LIST,
        PY_LINT,
        GO_TEST,
        GO_LIST,
        PYRIGHT,
        GO_BUILD,
    ],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    let program = cmd.program();
    if matches!(program, "pyright" | "basedpyright") {
        return (!cmd.has_flag(&["--outputjson", "-w", "--watch"]))
            .then(|| session(PYRIGHT, Diagnostics::new(cwd, pyright).with_summary()));
    }
    if !matches!(
        program,
        "pytest" | "python" | "python3" | "pip" | "pip3" | "uv" | "ruff" | "mypy" | "flake8" | "go"
    ) {
        return None;
    }
    let (first, second) = cmd.subcommand_pair(&[]);
    match (program, first, second) {
        ("pytest", _, _) | ("uv", Some("run"), Some("pytest")) => {
            Some(session(PY_PYTEST, Results::new("skipped", pytest)))
        }
        ("python" | "python3", _, _) if cmd.flag_value(&["-m"]) == Some("pytest") => {
            Some(session(PY_PYTEST, Results::new("skipped", pytest)))
        }
        ("pip" | "pip3", Some("list"), _) | ("uv", Some("pip"), Some("list"))
            if !matches!(cmd.flag_value(&["--format"]), Some("json" | "freeze")) =>
        {
            Some(session(PY_PIP_LIST, Pip::default()))
        }
        ("ruff", Some("check"), _) | ("mypy" | "flake8", _, _)
            if !cmd.has_flag(&["--watch"])
                && !cmd
                    .flag_value(&["--output-format"])
                    .is_some_and(|s| s.starts_with("json")) =>
        {
            Some(session(PY_LINT, Diagnostics::new(cwd, diagnostic)))
        }
        ("go", Some("build" | "vet"), _) if !cmd.has_flag(&["-json"]) => {
            Some(session(GO_BUILD, Diagnostics::new(cwd, go_build)))
        }
        ("go", Some("test"), _) if !cmd.has_flag(&["-json"]) => {
            Some(session(GO_TEST, Results::new("skipped", go_test)))
        }
        ("go", Some("list"), _)
            if cmd.has_flag(&["-m"])
                && !cmd.has_flag(&["-json", "-f"])
                && !cmd.flags().any(|s| s == "-m=false") =>
        {
            Some(rows(GO_LIST, ["Module", "Version", "Replacement"], module))
        }
        _ => None,
    }
}

fn pytest(line: &str) -> Option<(&str, crate::LensTone, &str)> {
    // The short summary repeats failures from verbose output. Keep only
    // node IDs from the result stream; totals handle quiet runs.
    let (name, rest) = line.split_once(char::is_whitespace)?;
    if !name.contains(".py") {
        return None;
    }
    let status = rest.split_whitespace().next()?;
    Some((status, result_tone(status)?, name))
}

#[derive(Default)]
struct Pip(LensTable);

impl Parser for Pip {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if line.starts_with("Package") && line.contains("Version") {
            let mut labels = vec!["Package", "Version"];
            if line.to_ascii_lowercase().contains("location") {
                labels.push("Location");
            }
            self.0 = LensTable::new(labels, |_| false);
        } else if !self.0.columns.is_empty()
            && !line.starts_with('-')
            && let Some(fields) = fields_with_tail(line, self.0.columns.len())
            && fields[0]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            && fields[1].starts_with(|c: char| c.is_ascii_digit())
        {
            self.0.push_fields(&fields, |_, s| text(s));
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.0.node()
    }
}

fn diagnostic(d: &mut Diagnostics, line: &str) -> Option<()> {
    let (file, rest) = line.split_once(':')?;
    let (row, col, message) = location(rest)?;
    let message = message.trim();
    let code = message.split_whitespace().next()?;
    if !matches!(code, "error:" | "warning:" | "note:")
        && !(code.starts_with(|c: char| c.is_ascii_uppercase())
            && code.ends_with(|c: char| c.is_ascii_digit()))
    {
        return None;
    }
    d.add(
        Some(file),
        row,
        col,
        message,
        code.starts_with(['W', 'w']) || code == "note:",
    )
}

fn pyright(d: &mut Diagnostics, line: &str) -> Option<()> {
    let (position, message) = line.split_once(" - ")?;
    let (file, row, col) = coordinates(position)?;
    let (level, message) = message.split_once(':')?;
    if matches!(level, "warning" | "error") {
        d.add(Some(file), row, Some(col), message, level == "warning")?;
    }
    Some(())
}

fn go_build(d: &mut Diagnostics, line: &str) -> Option<()> {
    let (position, message) = line.split_once(": ")?;
    let (file, row, col) = coordinates(position)?;
    if file.ends_with(".go") {
        d.add(Some(file), row, Some(col), message, false)?;
    }
    Some(())
}

fn go_test(line: &str) -> Option<(&str, crate::LensTone, &str)> {
    let (status, name) = if let Some(test) = line.strip_prefix("--- ") {
        let (status, description) = test.split_once(": ")?;
        (status, description.split_whitespace().next()?)
    } else {
        let mut fields = line.split_whitespace();
        let status = fields.next()?;
        if !matches!(status, "ok" | "?" | "FAIL") {
            return None;
        }
        (status, fields.next()?)
    };
    Some((status, result_tone(status)?, name))
}

fn module(line: &str) -> Option<[LensCell; 3]> {
    let (module, replacement) = line.split_once(" => ").unwrap_or((line, ""));
    let mut words = module.split_whitespace();
    let name = words.next()?;
    let version = words.next().unwrap_or("");
    if name.contains(':')
        || words.next().is_some()
        || (!version.is_empty() && !version.starts_with('v'))
    {
        return None;
    }
    Some([text(name), text(version), text(replacement)])
}
