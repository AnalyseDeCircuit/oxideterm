// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arg {
    Remote,
    Local,
    Mode,
}

use Arg::*;

#[derive(Clone, Copy)]
pub(crate) struct Spec {
    pub names: &'static [&'static str],
    pub flags: &'static str,
    pub min: usize,
    pub args: &'static [Arg],
    pub repeat: bool,
}

impl Spec {
    pub fn name(self) -> &'static str {
        self.names[0]
    }
    pub fn arg(self, index: usize) -> Option<Arg> {
        if self.repeat {
            self.args.first()
        } else {
            self.args.get(index)
        }
        .copied()
    }
    pub fn usage(self) -> String {
        let mut usage = self.names.join("/");
        if !self.flags.is_empty() {
            usage.push_str(&format!(" [-{}]", self.flags));
        }
        for (index, arg) in self.args.iter().enumerate() {
            let label = match arg {
                Remote => "remote",
                Local => "local",
                Mode => "octal",
            };
            if index < self.min {
                usage.push_str(&format!(" {label}"));
            } else {
                usage.push_str(&format!(" [{label}]"));
            }
        }
        if self.repeat {
            usage.push_str("...");
        }
        usage
    }
}

const fn spec(
    names: &'static [&'static str],
    flags: &'static str,
    min: usize,
    args: &'static [Arg],
) -> Spec {
    Spec {
        names,
        flags,
        min,
        args,
        repeat: false,
    }
}

pub(crate) const COMMANDS: &[Spec] = &[
    spec(&["pwd"], "", 0, &[]),
    spec(&["cd"], "", 0, &[Remote]),
    spec(&["ls"], "alh", 0, &[Remote]),
    spec(&["lpwd"], "", 0, &[]),
    spec(&["lcd"], "", 0, &[Local]),
    spec(&["lls"], "alh", 0, &[Local]),
    spec(&["lmkdir"], "", 1, &[Local]),
    spec(&["mkdir"], "", 1, &[Remote]),
    spec(&["rmdir"], "", 1, &[Remote]),
    spec(&["rm"], "", 1, &[Remote]),
    spec(&["rename", "mv"], "", 2, &[Remote, Remote]),
    spec(&["chmod"], "", 2, &[Mode, Remote]),
    spec(&["stat"], "", 1, &[Remote]),
    spec(&["get"], "r", 1, &[Remote, Local]),
    spec(&["put"], "r", 1, &[Local, Remote]),
    Spec {
        repeat: true,
        ..spec(&["mget"], "r", 1, &[Remote])
    },
    Spec {
        repeat: true,
        ..spec(&["mput"], "r", 1, &[Local])
    },
    spec(&["help", "?"], "", 0, &[]),
    spec(&["clear"], "", 0, &[]),
    spec(&["exit", "quit", "bye"], "", 0, &[]),
];

pub(crate) fn lookup(name: &str) -> Option<Spec> {
    COMMANDS.iter().copied().find(|s| s.names.contains(&name))
}
