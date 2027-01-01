#[derive(Clone, Copy)]
pub struct CommandInvocation<'a> {
    pub line: &'a str,
    pub typed: &'a str,
    pub cwd: Option<&'a str>,
}

pub struct ParsedCommand {
    program: String,
    args: Vec<String>,
}

impl ParsedCommand {
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = lex(line)?.into_iter().peekable();
        loop {
            let word = words.next()?;
            if assignment(&word) {
                continue;
            }
            let program = word.rsplit('/').next()?;
            let valued: &[&str] = match program {
                "sudo" => &[
                    "-u",
                    "-g",
                    "-C",
                    "-h",
                    "-p",
                    "-r",
                    "-t",
                    "-T",
                    "-U",
                    "--user",
                    "--group",
                    "--close-from",
                    "--host",
                    "--prompt",
                    "--role",
                    "--type",
                    "--command-timeout",
                    "--other-user",
                    "--chdir",
                    "-D",
                ],
                "env" => &["-u", "--unset", "-C", "--chdir"],
                "time" => &["-f", "--format", "-o", "--output"],
                "command" | "nohup" => &[],
                "" => return None,
                _ => {
                    return Some(Self {
                        program: program.into(),
                        args: words.collect(),
                    });
                }
            };
            while words.peek().is_some_and(|arg| arg.starts_with('-')) {
                let flag = words.next()?;
                if flag == "--" {
                    break;
                }
                if flag == "--help" {
                    return Some(Self {
                        program: program.into(),
                        args: vec![flag],
                    });
                }
                if flag == "--version"
                    || (program == "env"
                        && (flag.starts_with("-S")
                            || flag.starts_with("--split-string")
                            || matches!(flag.as_str(), "-0" | "--null")))
                    || (program == "command" && matches!(flag.as_str(), "-v" | "-V"))
                {
                    return None;
                }
                if valued.contains(&flag.as_str()) {
                    words.next()?;
                }
            }
            if program == "env" {
                while words.peek().is_some_and(|arg| assignment(arg)) {
                    words.next();
                }
                if words.peek().is_none() {
                    return Some(Self {
                        program: program.into(),
                        args: Vec::new(),
                    });
                }
            }
        }
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    pub fn subcommand(&self, valued_global_flags: &[&str]) -> Option<&str> {
        self.subcommand_pair(valued_global_flags).0
    }

    pub fn subcommand_pair(&self, valued_global_flags: &[&str]) -> (Option<&str>, Option<&str>) {
        let mut args = self.positionals(valued_global_flags);
        (args.next(), args.next())
    }

    pub(crate) fn positionals<'a>(&'a self, valued: &[&str]) -> impl Iterator<Item = &'a str> {
        let mut args = self.args.iter().map(String::as_str);
        let mut options = true;
        std::iter::from_fn(move || {
            loop {
                let arg = args.next()?;
                if !options || !arg.starts_with('-') || arg == "-" {
                    return Some(arg);
                }
                if arg == "--" {
                    options = false;
                } else if valued.contains(&arg) {
                    args.next()?;
                }
            }
        })
    }

    pub(crate) fn flags(&self) -> impl Iterator<Item = &str> {
        self.args
            .iter()
            .map(String::as_str)
            .take_while(|a| *a != "--")
    }

    pub fn has_flag(&self, flags: &[&str]) -> bool {
        self.flags()
            .any(|a| flags.contains(&a.split_once('=').map_or(a, |(key, _)| key)))
    }

    pub fn flag_value(&self, flags: &[&str]) -> Option<&str> {
        let mut args = self.flags();
        while let Some(arg) = args.next() {
            for flag in flags {
                if arg == *flag {
                    return args.next();
                }
                if let Some(rest) = arg.strip_prefix(flag) {
                    if let Some(value) = rest.strip_prefix('=') {
                        return Some(value);
                    }
                    if flag.len() == 2 && !flag.starts_with("--") {
                        return Some(rest);
                    }
                }
            }
        }
        None
    }

    pub fn has_any_flag_prefix(&self, prefixes: &[&str]) -> bool {
        self.flags()
            .any(|a| prefixes.iter().any(|p| a.starts_with(p)))
    }
}

fn assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// Only interpret words whose output belongs to one process. Double quotes
// still allow substitutions, whereas single quotes make the contents literal.
fn lex(line: &str) -> Option<Vec<String>> {
    let mut chars = line.trim_end_matches(['\r', '\n']).chars().peekable();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some('\''), _) => word.push(c),
            (_, '`') => return None,
            (_, '$') if chars.peek() == Some(&'(') => return None,
            (_, '\\') => {
                let escaped = chars.next()?;
                if escaped == '\n' {
                    continue;
                }
                if quote.is_some() && !matches!(escaped, '$' | '`' | '"' | '\\') {
                    word.push('\\');
                }
                word.push(escaped);
            }
            (Some(_), _) => word.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, '|' | '>' | '<' | ';' | '&' | '(' | ')' | '\n' | '\r') => return None,
            (None, ' ' | '\t') => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
                continue;
            }
            _ => word.push(c),
        }
        started = true;
    }
    if quote.is_some() {
        return None;
    }
    if started {
        words.push(word);
    }
    Some(words)
}
