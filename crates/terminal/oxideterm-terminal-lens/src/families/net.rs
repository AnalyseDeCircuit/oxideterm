use super::shared::short;
use super::{Parser, rows, session, table_rows};
use crate::parse::{badge, entry, fields_with_tail, metadata, summary, text};
use crate::{
    KeyValueEntry, Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTable, LensTone,
    MAX_LENS_ROWS, ParsedCommand, SummaryBadge, classify_status_tone,
};

const IP_ADDR: LensDescriptor = LensDescriptor {
    id: "net.ip_addr",
    title: "ip -br addr",
};
const IP_ROUTE: LensDescriptor = LensDescriptor {
    id: "net.ip_route",
    title: "ip route",
};
const LSOF: LensDescriptor = LensDescriptor {
    id: "net.lsof",
    title: "lsof -i",
};
const PING: LensDescriptor = LensDescriptor {
    id: "net.ping",
    title: "ping",
};
const DIG: LensDescriptor = LensDescriptor {
    id: "net.dig",
    title: "dig",
};
const CURL_HEAD: LensDescriptor = LensDescriptor {
    id: "net.curl_head",
    title: "curl -I",
};
const TRACE: LensDescriptor = LensDescriptor {
    id: "net.traceroute",
    title: "Network hops",
};
const HTTP: LensDescriptor = LensDescriptor {
    id: "net.http",
    title: "HTTP response",
};
const FIREWALL: LensDescriptor = LensDescriptor {
    id: "net.firewall",
    title: "Firewall",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "net",
    lenses: &[
        IP_ADDR, IP_ROUTE, LSOF, PING, DIG, CURL_HEAD, TRACE, HTTP, FIREWALL,
    ],
    open,
};

fn open(cmd: &ParsedCommand, _: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.program() {
        "traceroute" | "traceroute6" | "tracepath" => Some(table_rows(
            TRACE,
            ["Hop", "Host", "RTT"],
            |s| s != "Host",
            hop,
        )),
        "mtr" if cmd.has_flag(&["--report"]) || short(cmd, "r") => Some(table_rows(
            TRACE,
            ["Hop", "Host", "Loss%"],
            |s| s != "Host",
            report,
        )),
        "xh" | "http" => Some(session(HTTP, Headers::default())),
        "wget" if cmd.has_flag(&["--server-response", "--spider"]) || short(cmd, "S") => {
            Some(session(
                HTTP,
                Headers {
                    wget: true,
                    ..Headers::default()
                },
            ))
        }
        "ufw" if cmd.subcommand(&[]) == Some("status") => {
            Some(rows(FIREWALL, ["To", "Action", "From"], ufw))
        }
        "iptables" | "ip6tables" if lists_rules(cmd) => {
            Some(rows(FIREWALL, ["Target", "Action", "Details"], iptables))
        }
        "nft" if cmd.args() == ["list", "ruleset"] || cmd.args() == ["list", "tables"] => {
            Some(rows(FIREWALL, ["Target", "Action", "Details"], nft))
        }
        "ip" => {
            let (object, action) = cmd.subcommand_pair(&["-n", "-netns", "-family", "-f"]);
            if !matches!(
                action,
                None | Some("show" | "list" | "ls" | "dev" | "table" | "get")
            ) {
                return None;
            }
            match object? {
                "a" | "addr" | "address" | "l" | "link" if cmd.has_flag(&["-br", "--brief"]) => {
                    Some(rows(IP_ADDR, ["Interface", "State", "Addresses"], address))
                }
                "r" | "route" => Some(rows(
                    IP_ROUTE,
                    [
                        "Destination",
                        "Via",
                        "Device",
                        "Proto",
                        "Scope",
                        "Src",
                        "Metric",
                    ],
                    route,
                )),
                _ => None,
            }
        }
        "lsof"
            if cmd
                .flags()
                .any(|s| s.starts_with("-i") || s.starts_with("-nPi")) =>
        {
            Some(session(LSOF, Sockets::default()))
        }
        "ping" | "ping6" => Some(session(PING, Ping::default())),
        "dig" if !cmd.flags().any(|s| s == "+short") => Some(session(DIG, Dig::default())),
        "curl"
            if cmd.flags().any(|s| {
                s == "--head"
                    || s.strip_prefix('-').is_some_and(|f| {
                        f.contains('I') && f.chars().all(|c| "IsSLk4v6f".contains(c))
                    })
            }) =>
        {
            Some(session(CURL_HEAD, Headers::default()))
        }
        _ => None,
    }
}

fn address(line: &str) -> Option<[LensCell; 3]> {
    let fields = fields_with_tail(line, 3)?;
    let tone = match fields[1] {
        "UP" => LensTone::Success,
        "DOWN" | "LOWERLAYERDOWN" => LensTone::Error,
        "UNKNOWN" => LensTone::Muted,
        "DORMANT" => LensTone::Warning,
        _ => return None,
    };
    Some([text(fields[0]), badge(fields[1], tone), text(fields[2])])
}

fn route(line: &str) -> Option<[LensCell; 7]> {
    let mut words = line.split_whitespace();
    let mut fields = [""; 7];
    fields[0] = words.next()?;
    if fields[0] != "default"
        && fields[0]
            .split('/')
            .next()?
            .parse::<std::net::IpAddr>()
            .is_err()
    {
        return None;
    }
    while let Some(key) = words.next() {
        let index = match key {
            "via" => 1,
            "dev" => 2,
            "proto" => 3,
            "scope" => 4,
            "src" => 5,
            "metric" => 6,
            _ => continue,
        };
        fields[index] = words.next()?;
    }
    (!fields[1].is_empty() || !fields[2].is_empty()).then(|| fields.map(text))
}

#[derive(Default)]
struct Sockets {
    table: LensTable,
    indices: Vec<usize>,
    count: usize,
}

impl Parser for Sockets {
    fn push(&mut self, line: &str) {
        if self.table.columns.is_empty() {
            let labels: Vec<_> = line.split_whitespace().collect();
            let wanted = ["COMMAND", "PID", "USER", "FD", "TYPE", "NODE", "NAME"];
            let Some(indices) = wanted
                .iter()
                .map(|s| labels.iter().position(|h| h == s))
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            self.count = labels.len();
            self.indices = indices;
            self.table = LensTable::new(wanted, |s| s == "PID");
            return;
        }
        let Some(fields) = fields_with_tail(line, self.count) else {
            return;
        };
        if fields[self.indices[1]].parse::<u32>().is_err() {
            return;
        }
        self.table.push_row(self.indices.iter().map(|&i| {
            let s = fields[i];
            if let Some((_, state)) = s.rsplit_once(" (")
                && let Some(state @ ("LISTEN" | "ESTABLISHED")) = state.strip_suffix(')')
            {
                badge(s, classify_status_tone(state))
            } else {
                text(s)
            }
        }));
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

#[derive(Default)]
struct Ping {
    target: Option<String>,
    counts: Option<Vec<KeyValueEntry>>,
    rtt: Option<String>,
}

impl Parser for Ping {
    fn push(&mut self, line: &str) {
        if let Some(target) = line
            .strip_prefix("PING ")
            .or_else(|| line.strip_prefix("PING6 "))
        {
            self.target = target
                .split_whitespace()
                .next()
                .map(|s| s.trim_end_matches(':').into());
        } else if let Some(name) = line
            .strip_prefix("--- ")
            .and_then(|s| s.strip_suffix(" ping statistics ---"))
        {
            self.target = Some(name.into());
        } else if line.contains("packets transmitted") {
            let mut parts = line.split(',').map(str::trim);
            let Some(sent) = parts.next().and_then(|s| s.split_whitespace().next()) else {
                return;
            };
            let Some(received) = parts.next().and_then(|s| s.split_whitespace().next()) else {
                return;
            };
            let Some(loss) = parts.find_map(|s| s.strip_suffix("% packet loss")) else {
                return;
            };
            let Ok(pct) = loss.parse::<f32>() else { return };
            if sent.parse::<u64>().is_err() || received.parse::<u64>().is_err() {
                return;
            }
            let mut lost = entry("Packet Loss", format!("{loss}%"));
            lost.tone = if pct >= 100.0 {
                LensTone::Error
            } else if pct > 0.0 {
                LensTone::Warning
            } else {
                LensTone::Success
            };
            self.counts = Some(vec![
                entry("Transmitted", sent),
                entry("Received", received),
                lost,
            ]);
        } else if line.contains("min/avg/max")
            && let Some((_, times)) = line.split_once(" = ")
        {
            let values: Vec<_> = times
                .split_whitespace()
                .next()
                .unwrap_or("")
                .split('/')
                .take(3)
                .collect();
            if values.len() == 3 {
                self.rtt = Some(format!("{} ms", values.join("/")));
            }
        }
    }

    fn body(&self) -> Option<LensNode> {
        let mut fields = Vec::new();
        if let Some(target) = &self.target {
            fields.push(entry("Target", target));
        }
        fields.extend(self.counts.clone()?);
        if let Some(times) = &self.rtt {
            fields.push(entry("RTT min/avg/max", times));
        }
        metadata(fields)
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        self.counts
            .iter()
            .flatten()
            .map(|e| {
                summary(
                    format!("{} {}", e.value, e.key.to_ascii_lowercase()),
                    e.tone,
                )
            })
            .collect()
    }
}

#[derive(Default)]
struct Dig {
    answers: bool,
    table: LensTable,
    time: Option<String>,
    server: Option<String>,
}

impl Parser for Dig {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if line.starts_with(';') || line.is_empty() {
            self.answers = line == ";; ANSWER SECTION:";
            if let Some(time) = line.strip_prefix(";; Query time:") {
                self.time = Some(time.trim().into());
            } else if let Some(server) = line.strip_prefix(";; SERVER:") {
                self.server = Some(server.trim().into());
            }
            return;
        }
        if !self.answers {
            return;
        }
        let Some(fields) = fields_with_tail(line, 5) else {
            return;
        };
        if fields[1].parse::<u32>().is_err() || fields[4].is_empty() {
            return;
        }
        if self.table.columns.is_empty() {
            self.table = LensTable::new(["Name", "TTL", "Class", "Type", "Data"], |s| s == "TTL");
        }
        self.table.push_fields(&fields, |label, s| {
            if label == "Type" {
                badge(s, LensTone::Accent)
            } else {
                text(s)
            }
        });
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        self.time
            .iter()
            .chain(&self.server)
            .map(|s| summary(s, LensTone::Info))
            .collect()
    }
}

#[derive(Default)]
struct Headers {
    wget: bool,
    ended: bool,
    status: Option<SummaryBadge>,
    entries: Vec<KeyValueEntry>,
}

impl Parser for Headers {
    fn push(&mut self, line: &str) {
        let line = if self.wget { line.trim_start() } else { line };
        if line.starts_with("HTTP/") {
            let Some(code) = line
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u16>().ok())
            else {
                return;
            };
            let tone = match code {
                200..=299 => LensTone::Success,
                300..=399 => LensTone::Info,
                400..=499 => LensTone::Warning,
                500..=599 => LensTone::Error,
                _ => return,
            };
            self.status = Some(summary(line, tone));
            self.ended = false;
            self.entries.clear();
            return;
        }
        if line.trim().is_empty() {
            self.ended = true;
        }
        if self.ended
            || self.status.is_none()
            || self.entries.len() >= MAX_LENS_ROWS
            || line.starts_with(char::is_whitespace)
        {
            return;
        }
        let Some((name, value)) = line.split_once(':') else {
            return;
        };
        let name = name.trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return;
        }
        if name.eq_ignore_ascii_case("set-cookie") || name.eq_ignore_ascii_case("authorization") {
            let mut hidden = entry(name, "••••");
            hidden.tone = LensTone::Muted;
            self.entries.push(hidden);
        } else {
            self.entries.push(entry(name, value.trim()));
        }
    }

    fn body(&self) -> Option<LensNode> {
        let status = self.status.as_ref()?;
        if self.entries.is_empty() {
            let mut field = entry("Status", &status.label);
            field.tone = status.tone;
            return metadata(vec![field]);
        }
        metadata(self.entries.clone())
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        self.status.iter().cloned().collect()
    }
}

fn hop(line: &str) -> Option<[LensCell; 3]> {
    let fields = fields_with_tail(line, 2)?;
    let number = fields[0].trim_end_matches([':', '?']);
    number.parse::<u32>().ok()?;
    let rest = fields[1];
    if rest.starts_with('*') || rest == "no reply" {
        return Some([text(number), badge(rest, LensTone::Muted), text("")]);
    }
    let (host, times) = rest.split_once(char::is_whitespace)?;
    if !times.contains("ms") {
        return None;
    }
    let times = times.trim_start();
    let times = if times.starts_with('(') {
        times.split_once(')')?.1.trim_start()
    } else {
        times
    };
    Some([text(number), text(host), text(times)])
}

fn report(line: &str) -> Option<[LensCell; 3]> {
    let mut words = line.split_whitespace();
    let number = words.next()?.trim_end_matches(['.', '|', '-', '+']);
    number.parse::<u32>().ok()?;
    let host = words.next()?;
    let loss = words.next()?;
    loss.strip_suffix('%')?.parse::<f32>().ok()?;
    let host = if matches!(host, "???" | "*") {
        badge(host, LensTone::Muted)
    } else {
        text(host)
    };
    Some([text(number), host, text(loss)])
}

// -L can be combined with destructive operations (notably -Z).
fn lists_rules(cmd: &ParsedCommand) -> bool {
    let mut list = false;
    for arg in cmd.args() {
        match arg.as_str() {
            "--list" => list = true,
            "--numeric" | "--verbose" | "--exact" | "--line-numbers" | "--table" | "--wait" => {}
            s if s.starts_with("--table=") => {}
            s if s.starts_with('-') => {
                if !s[1..].chars().all(|c| "Lnvxtw46".contains(c)) {
                    return false;
                }
                list |= s.contains('L');
            }
            _ => {}
        }
    }
    list
}

fn action(word: &str) -> Option<LensCell> {
    let name = word.to_ascii_uppercase();
    let tone = match name.as_str() {
        "ALLOW" | "ACCEPT" => LensTone::Success,
        "DROP" | "DENY" | "REJECT" => LensTone::Error,
        "LIMIT" => LensTone::Warning,
        _ => return None,
    };
    Some(badge(&name, tone))
}

fn ufw(line: &str) -> Option<[LensCell; 3]> {
    let line = line.trim();
    let line = if line.starts_with('[') {
        line.split_once(']')?.1.trim()
    } else {
        line
    };
    for word in line.split_whitespace() {
        if let Some(badge) = action(word) {
            let (to, from) = line.split_once(word)?;
            let from = from.trim_start();
            let from = from
                .strip_prefix("IN ")
                .or_else(|| from.strip_prefix("OUT "))
                .unwrap_or(from);
            if !to.trim().is_empty() && !from.trim().is_empty() {
                return Some([text(to.trim_end()), badge, text(from.trim())]);
            }
        }
    }
    None
}

fn iptables(line: &str) -> Option<[LensCell; 3]> {
    let mut fields = line
        .split_whitespace()
        .skip_while(|s| s.starts_with(|c: char| c.is_ascii_digit()));
    let verdict = fields.next()?;
    let badge = action(verdict)?;
    let proto = fields.next()?;
    let target = fields.find(|s| s.starts_with("dpt:")).unwrap_or(proto);
    Some([
        text(target),
        badge,
        text(line.split_once(verdict)?.1.trim()),
    ])
}

fn nft(line: &str) -> Option<[LensCell; 3]> {
    let line = line.trim().trim_end_matches(';');
    if let Some(table) = line.strip_prefix("table ") {
        if table.ends_with('{') {
            return None;
        }
        let (family, name) = table.split_once(' ')?;
        return Some([text(name), badge("TABLE", LensTone::Info), text(family)]);
    }
    let mut words = line.split_whitespace();
    let verdict = words.next_back()?;
    let details = line.strip_suffix(verdict)?.trim_end();
    Some([
        text(words.next_back().unwrap_or("any")),
        action(verdict)?,
        text(details),
    ])
}
