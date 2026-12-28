//! Untrusted program metadata stays separate from grid damage and session identity.
use base64::Engine;
use parking_lot::Mutex;
use std::sync::Arc;
use zeroize::Zeroizing;

use crate::event::{Event, EventListener};

type Text = Zeroizing<String>;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum State {
    Idle,
    Done,
    Working,
    Warning,
    Error,
    Blocked,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Need {
    Permission,
    Question,
    Authentication,
}

#[derive(Clone)]
pub struct Record {
    id: Text,
    pub state: State,
    pub progress: Option<u8>,
    pub need: Option<Need>,
    pub app: Option<Text>,
    pub title: Option<Text>,
    pub message: Option<Text>,
}

impl Record {
    fn new(id: &str, state: State) -> Self {
        Self {
            id: Text::new(id.into()),
            state,
            progress: None,
            need: None,
            app: None,
            title: None,
            message: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct Context {
    id: Text,
    pub kind: Option<Text>,
    pub user: Option<Text>,
    pub host: Option<Text>,
    pub target_user: Option<Text>,
    pub target_host: Option<Text>,
    pub container: Option<Text>,
    pub command: Option<Text>,
}

#[derive(Default, Clone)]
pub struct Activity {
    pub records: Vec<Record>,
    pub contexts: Vec<Context>,
}

impl Activity {
    pub fn primary(&self) -> Option<&Record> {
        // Records are replaced in delivery order. Pending interaction wins;
        // otherwise the newest active task supersedes stale failures.
        self.records.iter().max_by_key(|r| match r.state {
            State::Blocked => 3,
            State::Working | State::Warning | State::Error => 2,
            State::Done => 1,
            State::Idle => 0,
        })
    }

    pub fn application(&self, record: &Record) -> Option<&str> {
        let mut id = record.id.as_str();
        loop {
            if let Some(name) = self
                .records
                .iter()
                .find(|r| r.id.as_str() == id)
                .and_then(|r| r.app.as_ref())
            {
                return Some(name.as_str());
            }
            if id.is_empty() {
                return None;
            }
            id = id.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }

    pub fn prompt(&mut self) {
        self.records
            .retain(|r| !matches!(r.state, State::Working | State::Blocked | State::Warning));
    }

    pub fn disconnect(&mut self) {
        self.prompt();
        self.contexts.clear();
    }
}

// At most one outstanding delivery per terminal, even if every byte batch contains progress.
#[derive(Default)]
struct Data {
    value: Activity,
    // Shell boundaries are a fallback for one command, never an OSC 7501
    // producer. Keep prior native records intact for child updates and clears.
    shell: Option<State>,
    native: bool,
    queued: bool,
}
#[derive(Clone, Default)]
pub struct Signals(Arc<Mutex<Data>>);

impl Signals {
    pub fn take_snapshot(&self) -> Activity {
        let mut data = self.0.lock();
        data.queued = false;
        if let Some(state) = data.shell
            && (data.native || data.value.records.is_empty())
        {
            return Activity {
                records: if state == State::Idle { Vec::new() } else { vec![Record::new("", state)] },
                contexts: data.value.contexts.clone(),
            };
        }
        data.value.clone()
    }
    fn change(&self, listener: &impl EventListener, f: impl FnOnce(&mut Data) -> bool) {
        let mut data = self.0.lock();
        if f(&mut data) && !std::mem::replace(&mut data.queued, true) {
            drop(data);
            listener.send_event(Event::Activity(self.clone()));
        }
    }
    pub(crate) fn command_started(&self, listener: &impl EventListener) {
        self.change(listener, |d| {
            if d.shell == Some(State::Working)
                || d.value.records.iter().any(|r| {
                    matches!(r.state, State::Working | State::Blocked | State::Warning)
                })
            {
                return false;
            }
            if !d.native {
                d.value.records.clear();
            }
            d.shell = Some(State::Working);
            true
        });
    }
    pub(crate) fn command_finished(&self, listener: &impl EventListener, code: Option<i32>) {
        self.change(listener, |d| {
            // An unmatched D (e.g. an empty prompt) has no exit status to display.
            if d.shell != Some(State::Working) {
                return false;
            }
            // Don't resurrect a previous agent's result on Ctrl+C or missing status.
            d.shell = Some(match code {
                None | Some(130) => State::Idle,
                Some(0) => State::Done,
                Some(_) => State::Error,
            });
            true
        });
    }
    pub(crate) fn prompt(&self, listener: &impl EventListener) {
        self.change(listener, |d| {
            let n = d.value.records.len();
            d.value.prompt();
            if d.shell == Some(State::Working) {
                d.shell = Some(State::Idle);
                return true;
            }
            n != d.value.records.len()
        });
    }
    pub(crate) fn reset(&self, listener: &impl EventListener, disconnect: bool) {
        self.change(listener, |d| {
            if disconnect {
                d.value.contexts.clear();
            }
            d.native = false;
            d.shell = None;
            d.value.records.clear();
            true
        });
    }
}

fn token(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
}

fn safe(s: &str) -> Text {
    Text::new(s.chars().filter(|c|!matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')).collect())
}

fn decoded(s: &str, limit: usize) -> Option<Text> {
    if s.len() > limit.div_ceil(3) * 4 {
        return None;
    }
    let bytes = Zeroizing::new(if s.len().is_multiple_of(4) {
        crate::stream::BASE64.decode(s).ok()?
    } else {
        base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(s)
            .ok()?
    });
    let value = std::str::from_utf8(&bytes).ok()?;
    (value.len() <= limit && !value.chars().any(char::is_control)).then(|| safe(value))
}

fn report(payload: &[u8]) -> Option<(Record, bool)> {
    if payload.len() > 4087 {
        return None;
    }
    let mut record = Record::new("", State::Idle);
    let mut status = None;
    for field in std::str::from_utf8(payload).ok()?.split(':') {
        let Some((key, value)) = field.split_once('=') else {
            continue;
        };
        let (key, v) = (key.trim_ascii(), value.trim_ascii());
        if key.len() > 16 {
            return None;
        }
        if !key.bytes().all(|b| b.is_ascii_lowercase())
            || !v
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.,+/=-".contains(&b))
        {
            if key == "id" {
                return None;
            }
            continue;
        }
        match key {
            "state" => status = Some(v),
            "id" => {
                if v.len() > 128 || v.split('/').count() > 8 || !v.split('/').all(token) {
                    return None;
                }
                record.id = Text::new(v.into());
            }
            "app" => {
                if v.len() > 32 {
                    return None;
                }
                record.app = token(v).then(|| Text::new(v.into()));
            }
            "kind" => {
                record.need = match v {
                    "permission" => Some(Need::Permission),
                    "question" => Some(Need::Question),
                    "auth" => Some(Need::Authentication),
                    _ => None,
                }
            }
            "progress" => record.progress = v.parse::<u8>().ok().filter(|p| *p <= 100),
            "title" => record.title = Some(decoded(v, 192)?),
            "msg" => record.message = Some(decoded(v, 2048)?),
            _ => (),
        }
    }
    record.state = match status? {
        "idle" => State::Idle,
        "working" => State::Working,
        "blocked" => State::Blocked,
        "done" => State::Done,
        "error" => State::Error,
        "clear" => return Some((record, true)),
        _ => return None,
    };
    if !matches!(record.state, State::Blocked | State::Working) {
        record.progress = None;
    }
    if record.state != State::Blocked {
        record.need = None;
    }
    Some((record, false))
}

fn context_text(value: &str) -> Option<Text> {
    if value.len() > 256 || value.chars().any(char::is_control) {
        return None;
    }
    Some(safe(
        &value
            .replace("\\x3b", ";")
            .replace("\\x3B", ";")
            .replace("\\x5c", "\\")
            .replace("\\x5C", "\\"),
    ))
}

pub(crate) fn update(slot: &std::sync::OnceLock<Signals>, listener: &impl EventListener, params: &[&[u8]]) {
    match params {
        [b"7501", b"?"] => listener.send_event(Event::PtyWrite("\x1b]7501;?\x1b\\".into())),
        [b"7501", payload] => {
            let Some((record, clear)) = report(payload) else {
                return;
            };
            slot.get_or_init(Signals::default).change(listener, |d| {
                d.shell = None;
                if !d.native {
                    d.value.records.clear();
                }
                d.native = true;
                let records = &mut d.value.records;
                records.retain(|r| {
                    r.id != record.id
                        && !(clear
                            && (record.id.is_empty()
                                || r.id
                                    .strip_prefix(record.id.as_str())
                                    .is_some_and(|rest| rest.starts_with('/'))))
                });
                if !clear {
                    if records.len() == 256 {
                        records.remove(0);
                    }
                    records.push(record);
                }
                true
            });
        }
        [b"9", b"4", state, rest @ ..] if rest.len() <= 1 => {
            let state = match *state {
                b"0" => None,
                b"1" | b"3" => Some(State::Working),
                b"2" => Some(State::Error),
                b"4" => Some(State::Warning),
                _ => return,
            };
            let progress = rest
                .first()
                .and_then(|s| std::str::from_utf8(s).ok()?.parse::<u8>().ok())
                .filter(|n| *n <= 100);
            let indeterminate = params[2] == b"3";
            if params[2] == b"1" && progress.is_none() {
                return;
            }
            slot.get_or_init(Signals::default).change(listener, |d| {
                if d.native {
                    return false;
                }
                let last = d.value.records.first().and_then(|r| r.progress);
                d.value.records.clear();
                if let Some(state) = state {
                    let mut record = Record::new("", state);
                    if !indeterminate {
                        record.progress = progress.or(last);
                    }
                    d.value.records.push(record);
                }
                true
            });
        }
        [b"3008", op, fields @ ..] => {
            let Ok(op) = std::str::from_utf8(op) else {
                return;
            };
            let Some((verb, id)) = op.split_once('=') else {
                return;
            };
            if !matches!(verb, "start" | "end")
                || !(1..=64).contains(&id.len())
                || !id.bytes().all(|b| (32..=126).contains(&b))
            {
                return;
            }
            let mut ctx = Context {
                id: Text::new(id.into()),
                ..Default::default()
            };
            for field in fields {
                let Some((key, value)) = std::str::from_utf8(field)
                    .ok()
                    .and_then(|s| s.split_once('='))
                else {
                    continue;
                };
                let Some(value) = context_text(value) else {
                    continue;
                };
                match key {
                    "type" => ctx.kind = Some(value),
                    "user" => ctx.user = Some(value),
                    "hostname" => ctx.host = Some(value),
                    "targetuser" => ctx.target_user = Some(value),
                    "targethost" => ctx.target_host = Some(value),
                    "container" | "vm" => ctx.container = Some(value),
                    "comm" => ctx.command = Some(value),
                    _ => (),
                }
            }
            slot.get_or_init(Signals::default).change(listener, |d| {
                let stack = &mut d.value.contexts;
                if let Some(index) = stack.iter().position(|c| c.id == ctx.id) {
                    stack.truncate(index);
                } else if verb == "end" || stack.len() >= 32 {
                    return false;
                }
                if verb == "start" {
                    stack.push(ctx);
                }
                true
            });
        }
        _ => (),
    }
}
