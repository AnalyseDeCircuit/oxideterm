// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use super::Shell;

// Modified per stdlib implementation.
// https://github.com/rust-lang/rust/blob/6707bf0f59485cf054ac1095725df43220e4be20/library/std/src/sys/args/windows.rs#L174
fn push_escaped_arg(cmd: &mut String, arg: &str) {
    let arg_bytes = arg.as_bytes();
    let quote = arg_bytes.iter().any(|c| *c == b' ' || *c == b'\t') || arg_bytes.is_empty();
    if quote {
        cmd.push('"');
    }

    let mut backslashes: usize = 0;
    for x in arg.chars() {
        if x == '\\' {
            backslashes += 1;
        } else {
            if x == '"' {
                // Add n+1 backslashes to total 2n+1 before internal '"'.
                cmd.extend((0..=backslashes).map(|_| '\\'));
            }
            backslashes = 0;
        }
        cmd.push(x);
    }

    if quote {
        // Add n backslashes to total 2n before ending '"'.
        cmd.extend((0..backslashes).map(|_| '\\'));
        cmd.push('"');
    }
}

fn push_cmd_command(cmd: &mut String, args: &[String]) {
    if let [command] = args {
        // A single payload is already cmd.exe syntax, not a CRT argument.
        cmd.push(' ');
        cmd.push_str(command);
        return;
    }

    // Preserve argument boundaries for callers supplying a split command.
    // cmd.exe removes the outer pair if the command itself starts with a quote.
    let start = cmd.len();
    for arg in args {
        cmd.push(' ');
        if arg.is_empty()
            || (!arg.contains('"') && arg.contains([' ', '\t', '&', '|', '<', '>', '(', ')', '^']))
        {
            cmd.push('"');
            cmd.push_str(arg);
            cmd.push('"');
        } else {
            cmd.push_str(arg);
        }
    }
    if cmd[start..].starts_with(" \"") {
        cmd.insert(start + 1, '"');
        cmd.push('"');
    }
}

pub(super) fn cmdline(shell: &Shell, escape_args: bool) -> String {
    let mut cmd = String::new();
    if escape_args {
        push_escaped_arg(&mut cmd, &shell.program);
    } else {
        cmd.push_str(&shell.program);
    }

    let is_cmd = shell.program.rsplit(['\\', '/']).next().is_some_and(|name| {
        name.eq_ignore_ascii_case("cmd.exe") || name.eq_ignore_ascii_case("cmd")
    });
    let mut args = shell.args.iter();
    while let Some(arg) = args.next() {
        cmd.push(' ');
        if escape_args {
            push_escaped_arg(&mut cmd, arg);
            if is_cmd && (arg.eq_ignore_ascii_case("/c") || arg.eq_ignore_ascii_case("/k")) {
                push_cmd_command(&mut cmd, args.as_slice());
                break;
            }
        } else {
            cmd.push_str(arg);
        }
    }
    cmd
}

#[cfg(test)]
mod test {
    use super::{cmdline, push_escaped_arg, Shell};

    #[test]
    fn test_escape() {
        let test_set = vec![
            // Basic cases - no escaping needed
            ("abc", "abc"),
            // Cases requiring quotes (space/tab)
            ("", "\"\""),
            (" ", "\" \""),
            ("ab c", "\"ab c\""),
            ("ab\tc", "\"ab\tc\""),
            // Cases with backslashes only (no spaces, no quotes) - no quotes added
            ("ab\\c", "ab\\c"),
            // Cases with quotes only (no spaces) - quotes escaped but no outer quotes
            ("ab\"c", "ab\\\"c"),
            ("\"", "\\\""),
            ("a\"b\"c", "a\\\"b\\\"c"),
            // Cases requiring both quotes and escaping (contains spaces)
            ("ab \"c", "\"ab \\\"c\""),
            ("a \"b\" c", "\"a \\\"b\\\" c\""),
            // Complex real-world cases
            ("C:\\Program Files\\", "\"C:\\Program Files\\\\\""),
            ("C:\\Program Files\\a.txt", "\"C:\\Program Files\\a.txt\""),
            (
                r#"sh -c "cd /home/user; ARG='abc' \""'${SHELL:-sh}" -i -c '"'echo hello'""#,
                r#""sh -c \"cd /home/user; ARG='abc' \\\"\"'${SHELL:-sh}\" -i -c '\"'echo hello'\"""#,
            ),
        ];

        for (input, expected) in test_set {
            let mut escaped_arg = String::new();
            push_escaped_arg(&mut escaped_arg, input);
            assert_eq!(escaped_arg, expected, "Failed for input: {}", input);
        }
    }

    #[test]
    fn test_cmdline() {
        let echo = Shell::new("echo".into(), vec!["hello world".into()]);
        assert_eq!(cmdline(&echo, false), "echo hello world");
        assert_eq!(cmdline(&echo, true), "echo \"hello world\"");
        let tool = Shell::new(
            r"C:\Program Files\Tool\tool.exe".into(),
            vec!["".into(), "a\\\"b".into()],
        );
        assert_eq!(cmdline(&tool, true), r#""C:\Program Files\Tool\tool.exe" "" a\\\"b"#);

        let command = r#"type "C:\folder name\input.txt""#;
        let cmd = Shell::new(
            r"C:\System Tools\CMD.EXE".into(),
            vec!["/d".into(), "/s".into(), "/C".into(), command.into()],
        );
        assert_eq!(
            cmdline(&cmd, true),
            r#""C:\System Tools\CMD.EXE" /d /s /C type "C:\folder name\input.txt""#,
        );
        let tool = Shell::new("othercmd.exe".into(), vec!["/c".into(), command.into()]);
        assert_eq!(cmdline(&tool, true), r#"othercmd.exe /c "type \"C:\folder name\input.txt\"""#);
        let split = Shell::new(
            "cmd.exe".into(),
            vec!["/c".into(), "type".into(), r"C:\folder name\input.txt".into(), "".into()],
        );
        assert_eq!(cmdline(&split, true), r#"cmd.exe /c type "C:\folder name\input.txt" """#);
        let quoted = Shell::new(
            "cmd".into(),
            vec!["/s".into(), "/K".into(), r"C:\Program Files\tool.exe".into(), "a&b".into()],
        );
        assert_eq!(cmdline(&quoted, true), r#"cmd /s /K ""C:\Program Files\tool.exe" "a&b"""#);
    }
}
