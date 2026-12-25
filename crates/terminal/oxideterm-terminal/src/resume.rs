//! OSC 7577 is restricted to manually opened local PTYs. No shell command text is generated.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD},
};
use oxideterm_secret_store::NativeSecretStore;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

pub(crate) const TOKEN: &str = "OSC7577_TOKEN";
const SLOT: &str = "local-program";
static SESSION: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());
static ORDER: AtomicU64 = AtomicU64::new(1);
static WRITER: parking_lot::Mutex<u64> = parking_lot::Mutex::new(0);

pub fn allowed() -> bool {
    #[cfg(unix)]
    // SAFETY: geteuid has no arguments and does not access application memory.
    {
        unsafe { libc::geteuid() != 0 && libc::geteuid() == libc::getuid() }
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub(crate) struct Verifier {
    secret: Zeroizing<String>,
    owner: String,
    pub(crate) shell_pid: Option<u32>,
    times: HashMap<u32, (u64, Arc<AtomicU64>)>,
    current: Option<u32>,
}

fn store() -> NativeSecretStore {
    NativeSecretStore::os_only("OxideTerm.ProgramResume")
}

fn field<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    body.split(':').find_map(|p| {
        p.split_once('=')
            .filter(|(k, _)| *k == name)
            .map(|(_, v)| v)
    })
}

fn decode(s: &str) -> Option<Zeroizing<String>> {
    let bytes = Zeroizing::new(if s.len().is_multiple_of(4) {
        STANDARD.decode(s).ok()?
    } else {
        STANDARD_NO_PAD.decode(s).ok()?
    });
    let s = std::str::from_utf8(&bytes).ok()?;
    if s.chars().any(char::is_control) {
        return None;
    }
    Some(Zeroizing::new(s.into()))
}

fn valid(body: &str) -> bool {
    let mut keys = std::collections::HashSet::new();
    for pair in body.split(':') {
        let Some((k, v)) = pair.split_once('=') else {
            return false;
        };
        if k.is_empty()
            || k.len() > 32
            || keys.len() >= 64
            || !keys.insert(k)
            || !k.bytes().all(|c| c.is_ascii_lowercase())
            || !v
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.,+/=-".contains(&c))
        {
            return false;
        }
        match k {
            "mac" => return false,
            "pid" | "time" if v.starts_with('0') || !v.bytes().all(|b| b.is_ascii_digit()) => {
                return false;
            }
            "need"
                if v.split(',')
                    .any(|s| !matches!(s, "pid" | "time" | "argv" | "cwd" | "clear")) =>
            {
                return false;
            }
            "clear" if v != "1" => return false,
            "cwd" if !decode(v).is_some_and(|s| Path::new(s.as_str()).is_absolute()) => {
                return false;
            }
            "argv" => {
                for (index, arg) in v.split(',').enumerate() {
                    let Some(arg) = decode(arg) else {
                        return false;
                    };
                    if index >= 256
                        || (index == 0
                            && (arg.is_empty()
                                || (!Path::new(arg.as_str()).is_absolute()
                                    && (arg.starts_with('-')
                                        || arg.contains(['/', '\\', ':'])
                                        || matches!(arg.as_str(), "." | "..")))))
                    {
                        return false;
                    }
                }
            }
            _ => (),
        }
    }
    keys.contains("pid")
        && keys.contains("time")
        && (keys.contains("argv") ^ keys.contains("clear"))
}

impl Verifier {
    pub(crate) fn new() -> Self {
        Self {
            secret: Zeroizing::new(URL_SAFE_NO_PAD.encode(rand10::random::<[u8; 32]>())),
            owner: uuid::Uuid::new_v4().to_string(),
            shell_pid: None,
            times: HashMap::new(),
            current: None,
        }
    }

    pub(crate) fn install(&self, env: &mut HashMap<String, String>) {
        env.insert(TOKEN.into(), self.secret.to_string());
    }

    pub(crate) fn receive(&mut self, packet: &[u8]) -> Option<Update> {
        self.receive_at(
            packet,
            SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs(),
        )
    }

    fn receive_at(&mut self, packet: &[u8], now: u64) -> Option<Update> {
        let (body, mac) = std::str::from_utf8(packet).ok()?.rsplit_once(":mac=")?;
        if mac.len() != 64 {
            return None;
        }
        let digest = Sha256::new()
            .chain_update(body.as_bytes())
            .chain_update(b":")
            .chain_update(self.secret.as_bytes())
            .finalize();
        if !bool::from(format!("{digest:x}").as_bytes().ct_eq(mac.as_bytes())) {
            return None;
        }
        let time = field(body, "time")?.parse::<u64>().ok()?;
        let pid = field(body, "pid")?.parse::<u32>().ok()?;
        if pid == 0
            || pid > i32::MAX as u32
            || now.abs_diff(time) > 60
            || self.times.get(&pid).is_some_and(|(last, _)| *last > time)
            || (self.times.len() >= 128 && !self.times.contains_key(&pid))
        {
            return None;
        }
        let clear = !valid(body) || field(body, "clear").is_some();
        #[cfg(unix)]
        if !clear {
            // SAFETY: getsid only accepts numeric process ids. Restrict ownership to this PTY session.
            let shell = self.shell_pid? as i32;
            let sid = unsafe { libc::getsid(shell) };
            if sid < 0 || unsafe { libc::getsid(pid as i32) } != sid {
                return None;
            }
        }
        self.times.entry(pid).or_default().0 = time;
        if !clear {
            self.current = Some(pid);
        } else if self.current == Some(pid) {
            self.current = None;
        }
        self.update(pid, (!clear).then(|| Zeroizing::new(body.to_owned())))
    }

    fn update(&self, pid: u32, body: Option<Zeroizing<String>>) -> Option<Update> {
        let latest = self.times.get(&pid)?.1.clone();
        let order = ORDER.fetch_add(1, Ordering::Relaxed);
        latest.store(order, Ordering::Release);
        Some(Update {
            order,
            latest,
            key: format!("{}:{}:{}", *SESSION, self.owner, pid),
            body,
        })
    }

    /// Check on an existing process observation or shell boundary, not on every read.
    /// A prompt alone cannot invalidate a suspended or background process.
    pub(crate) fn retire(&mut self, exited: bool) -> Option<Update> {
        let pid = self.current?;
        if !exited {
            #[cfg(unix)]
            {
                let shell = self.shell_pid? as i32;
                // SAFETY: these calls only inspect the two numeric process ids.
                let sid = unsafe { libc::getsid(shell) };
                if sid < 0 || unsafe { libc::getsid(pid as i32) } == sid {
                    return None;
                }
            }
            #[cfg(not(unix))]
            return None;
        }
        self.current = None;
        self.update(pid, None)
    }
}

pub struct Update {
    latest: Arc<AtomicU64>,
    order: u64,
    key: String,
    body: Option<Zeroizing<String>>,
}

impl Update {
    pub fn save(&self) -> anyhow::Result<()> {
        // Background writes may arrive out of order. A clear cannot delete another PTY's record.
        let mut last = WRITER.lock();
        if self.order != self.latest.load(Ordering::Acquire) || self.order <= *last {
            return Ok(());
        }
        let store = store();
        if let Some(body) = &self.body {
            let bytes = Zeroizing::new(format!("{}\n{}", self.key, body.as_str()));
            store.store(SLOT, &bytes)?;
            // Only a committed save supersedes saves from other owners.
            *last = self.order;
        } else if store
            .get_preserving_multiline(SLOT)?
            .is_some_and(|s| s.lines().next() == Some(self.key.as_str()))
        {
            store.delete(SLOT)?;
        }
        Ok(())
    }
}

pub struct Candidate {
    pub command: crate::LocalCommand,
    pub cwd: Option<PathBuf>,
}

impl Candidate {
    pub fn preview(&self) -> Zeroizing<String> {
        // Show argument boundaries and escape direction controls before approval.
        let mut text = Zeroizing::new(format!("{:?}", self.command.program));
        for arg in self.command.args.iter() {
            text.push_str(&format!(" {arg:?}"));
        }
        if let Some(cwd) = &self.cwd {
            text.push_str(&format!("\n{cwd:?}"));
        }
        text
    }
}

pub fn take_previous(config: &crate::LocalPtyConfig) -> anyhow::Result<Option<Candidate>> {
    if !allowed() {
        return Ok(None);
    }
    let _guard = WRITER.lock();
    let store = store();
    let Some(data) = store.get_preserving_multiline(SLOT)? else {
        return Ok(None);
    };
    let Some((key, body)) = data.split_once('\n') else {
        return Ok(None);
    };
    if key.starts_with(SESSION.as_str()) {
        return Ok(None);
    }
    // Consume once, including on cancellation. Never retry a failed launch at startup.
    store.delete(SLOT)?;
    let shell = config.shell.clone().unwrap_or_else(crate::default_shell);
    let env = crate::oxideterm_terminal_env(config, &shell);
    let path = env.get("PATH").map(std::ffi::OsString::from).or_else(|| {
        if config
            .remove_env
            .iter()
            .any(|key| key.eq_ignore_ascii_case("PATH"))
        {
            None
        } else {
            std::env::var_os("PATH")
        }
    });
    Ok(candidate(body, path.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_accepts_only_the_signing_pty_and_fresh_unambiguous_arguments() {
        // Fixed protocol example, independently signed with OpenSSL.
        let wire=b"pid=74877:time=1795543200:clear=1:mac=c30603369f98fef581a4098be889175b0c74f0641e49f8b25f4326cb38f97c93";
        let mut verifier = Verifier::new();
        assert!(verifier.receive_at(wire, 1795543200).is_none());
        verifier.secret = Zeroizing::new("dummy-token-replace-me".into());
        assert!(verifier.receive_at(wire, 1795543261).is_none());
        let update = verifier.receive_at(wire, 1795543200).unwrap();
        assert!(update.body.is_none() && update.key.ends_with(":74877"));
        assert!(!valid("pid=1:time=2:argv=Li9ydW4uc2g="));
        assert!(!valid("pid=1:time=2:argv=YQ==:argv=Yg=="));
        assert!(!valid("pid=1:time=2:argv=YQ==:need=future"));
        #[cfg(unix)]
        {
            let plan = candidate("pid=1:time=2:argv=L2Jpbi9zaA==,YSBi,,JHg=", None).unwrap();
            assert_eq!(plan.command.program, Path::new("/bin/sh"));
            assert_eq!(plan.command.args.as_slice(), ["a b", "", "$x"]);
            assert!(candidate("pid=1:time=2:argv=c2g=", None).is_none());
            let plan =
                candidate("pid=1:time=2:argv=c2g=", Some(std::ffi::OsStr::new("/bin"))).unwrap();
            assert_eq!(plan.command.program, Path::new("/bin/sh"));
        }
    }
}

fn candidate(body: &str, path: Option<&std::ffi::OsStr>) -> Option<Candidate> {
    if !valid(body) {
        return None;
    }
    let mut args = Zeroizing::new(Vec::new());
    for arg in field(body, "argv")?.split(',') {
        args.push(std::mem::take(&mut *decode(arg)?));
    }
    let name = Zeroizing::new(args.remove(0));
    let mut program = PathBuf::from(name.as_str());
    if !program.is_absolute() {
        program = std::env::split_paths(path?)
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| {
                let p = dir.join(name.as_str());
                #[cfg(windows)]
                let p = if p.extension().is_none() {
                    p.with_extension("exe")
                } else {
                    p
                };
                crate::is_shell_executable(&p).then_some(p)
            })?;
    }
    #[cfg(windows)]
    if !program.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }
    if !crate::is_shell_executable(&program) {
        return None;
    }
    let cwd = if let Some(encoded) = field(body, "cwd") {
        let dir = PathBuf::from(decode(encoded)?.as_str());
        if !dir.is_dir() {
            return None;
        }
        Some(dir)
    } else {
        None
    };
    Some(Candidate {
        command: crate::LocalCommand { program, args },
        cwd,
    })
}
