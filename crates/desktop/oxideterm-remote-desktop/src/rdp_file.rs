//! Exchange connection settings with Microsoft Remote Desktop, never saved credentials.
use std::{
    fs::File,
    io::{self, Read},
    net::Ipv6Addr,
    path::Path,
};
use zeroize::Zeroizing;

pub struct RdpFile {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub domain: String,
    pub multimon: bool,
    pub alternate_shell: String,
    pub work_dir: String,
}

fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}
const MAX_FILE: usize = 1024 * 1024;
impl RdpFile {
    pub fn read(path: &Path) -> io::Result<Self> {
        let mut bytes = Zeroizing::new(Vec::new());
        File::open(path)?
            .take(MAX_FILE as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_FILE {
            return Err(invalid());
        }
        if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
            let little = bytes[0] == 0xff;
            if bytes.len() % 2 != 0 {
                return Err(invalid());
            }
            let units = Zeroizing::new(
                bytes[2..]
                    .chunks_exact(2)
                    .map(|c| {
                        if little {
                            u16::from_le_bytes([c[0], c[1]])
                        } else {
                            u16::from_be_bytes([c[0], c[1]])
                        }
                    })
                    .collect::<Vec<_>>(),
            );
            Self::parse(&Zeroizing::new(
                String::from_utf16(&units).map_err(|_| invalid())?,
            ))
        } else {
            Self::parse(
                std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                    .map_err(|_| invalid())?,
            )
        }
    }

    fn parse(text: &str) -> io::Result<Self> {
        let mut addr = None;
        let mut port = None;
        let mut username = String::new();
        let mut domain = String::new();
        let mut multimon = false;
        let mut alternate_shell = String::new();
        let mut work_dir = String::new();
        let mut gateway_host = false;
        let mut gateway_mode = None;
        for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
            let mut fields = line.splitn(3, ':');
            let key = fields.next().unwrap().to_ascii_lowercase();
            let kind = fields.next().ok_or_else(invalid)?;
            let value = fields.next().ok_or_else(invalid)?;
            match (key.as_str(), kind) {
                ("full address", "s") if addr.is_none() => addr = Some(value),
                ("server port", "i") if port.is_none() => port = Some(parse_port(value)?),
                ("username", "s") => username = value.into(),
                ("domain", "s") => domain = value.into(),
                ("use multimon", "i") => {
                    multimon = match value {
                        "1" => true,
                        "0" => false,
                        _ => return Err(invalid()),
                    }
                }
                ("alternate shell", "s") => alternate_shell = value.into(),
                ("shell working directory", "s") => work_dir = value.into(),
                ("gatewayhostname", "s") => gateway_host = !value.is_empty(),
                ("gatewayusagemethod", "i") => {
                    gateway_mode = Some(value.parse::<u32>().map_err(|_| invalid())?)
                }
                ("loadbalanceinfo" | "remoteapplicationprogram", "s") if !value.is_empty() => {
                    return Err(io::ErrorKind::Unsupported.into());
                }
                ("remoteapplicationmode", "i") if value != "0" => {
                    return Err(io::ErrorKind::Unsupported.into());
                }
                ("full address" | "server port" | "domain" | "username" | "use multimon", _) => {
                    return Err(invalid());
                }
                _ => {}
            }
        }
        // MSTSC retains an unused gateway hostname even after the user switches to direct mode.
        if (gateway_host && !matches!(gateway_mode, Some(0 | 4)))
            || matches!(gateway_mode, Some(1 | 2 | 3 | 5..))
        {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let address = addr.ok_or_else(invalid)?;
        let (host, inline_port) = if let Some(bracketed) = address.strip_prefix('[') {
            let (host, rest) = bracketed.split_once(']').ok_or_else(invalid)?;
            host.parse::<Ipv6Addr>().map_err(|_| invalid())?;
            (
                host,
                if rest.is_empty() {
                    None
                } else {
                    Some(parse_port(rest.strip_prefix(':').ok_or_else(invalid)?)?)
                },
            )
        } else if address.parse::<Ipv6Addr>().is_ok() {
            (address, None)
        } else if let Some((host, p)) = address.split_once(':') {
            (host, Some(parse_port(p)?))
        } else {
            (address, None)
        };
        if inline_port.zip(port).is_some_and(|(a, b)| a != b) {
            return Err(invalid());
        }
        let profile = Self {
            host: host.into(),
            port: inline_port.or(port).unwrap_or(3389),
            username,
            domain,
            multimon,
            alternate_shell,
            work_dir,
        };
        profile.validate()?;
        Ok(profile)
    }
    fn validate(&self) -> io::Result<()> {
        if self.host.is_empty()
            || self.port == 0
            || self
                .host
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || "/\\[]@".contains(c))
            || (self.host.contains(':') && self.host.parse::<Ipv6Addr>().is_err())
            || [
                &self.domain,
                &self.username,
                &self.alternate_shell,
                &self.work_dir,
            ]
            .iter()
            .any(|s| s.chars().any(char::is_control))
        {
            return Err(invalid());
        }
        Ok(())
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.validate()?;
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let text = format!(
            "full address:s:{host}:{}\r\nusername:s:{}\r\ndomain:s:{}\r\nuse multimon:i:{}\r\n",
            self.port,
            self.username,
            self.domain,
            u8::from(self.multimon)
        );
        let mut text = text;
        if !self.alternate_shell.is_empty() {
            text.push_str(&format!("alternate shell:s:{}\r\n", self.alternate_shell));
        }
        if !self.work_dir.is_empty() {
            text.push_str(&format!("shell working directory:s:{}\r\n", self.work_dir));
        }
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        oxideterm_atomic_file::durable_write(path, &bytes)
    }
}
fn parse_port(text: &str) -> io::Result<u16> {
    text.parse().ok().filter(|p| *p > 0).ok_or_else(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mstsc_file_preserves_ipv6_port_and_non_ascii_identity_without_password() {
        let path = tempfile::tempdir().unwrap();
        let p = path.path().join("client.rdp");
        let text = "full address:s:[2001:db8::1]:3390\r\nusername:s:林\r\ndomain:s:LAB\r\npassword 51:b:001122\r\nuse multimon:i:1\r\nalternate shell:s:notepad.exe\r\nshell working directory:s:C:\\Work\r\n";
        let bytes = [0xff, 0xfe]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect::<Vec<_>>();
        std::fs::write(&p, bytes).unwrap();
        let parsed = RdpFile::read(&p).unwrap();
        assert_eq!(
            (
                parsed.host.as_str(),
                parsed.port,
                parsed.username.as_str(),
                parsed.domain.as_str(),
                parsed.multimon
            ),
            ("2001:db8::1", 3390, "林", "LAB", true)
        );
        parsed.save(&p).unwrap();
        let bytes = std::fs::read(p).unwrap();
        assert_eq!(bytes[..2], [0xff, 0xfe]);
        let exported = String::from_utf16(
            &bytes[2..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert_eq!(exported, text.replace("password 51:b:001122\r\n", ""));
        assert!(RdpFile::parse("full address:s:target\ngatewayhostname:s:gateway").is_err());
    }
}
