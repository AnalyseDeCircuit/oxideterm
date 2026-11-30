/// USB redirection rules are first-match, with no implicit allow.
#[derive(Debug, Clone)]
pub struct UsbFilter(Vec<([Option<u16>; 4], bool)>);
impl std::str::FromStr for UsbFilter {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() > 8192 {
            return Err("USB filter too long");
        }
        let mut rules = vec![];
        for rule in s.split('|') {
            let mut parts = rule.split(',').map(str::trim);
            let mut fields = [None; 4];
            for (i, f) in fields.iter_mut().enumerate() {
                let v = parts.next().ok_or("missing USB filter field")?;
                if v != "-1" {
                    let n = if let Some(hex) = v.strip_prefix("0x") {
                        u16::from_str_radix(hex, 16)
                    } else {
                        v.parse::<u16>()
                    }
                    .map_err(|_| "invalid USB filter field")?;
                    if i == 0 && n > 255 {
                        return Err("invalid USB device class");
                    }
                    *f = Some(n);
                }
            }
            let allow = match parts.next() {
                Some("1") => true,
                Some("0") => false,
                _ => return Err("invalid USB filter action"),
            };
            if parts.next().is_some() {
                return Err("extra USB filter field");
            }
            rules.push((fields, allow));
        }
        Ok(Self(rules))
    }
}
impl UsbFilter {
    pub fn allows(&self, class: u8, vendor: u16, product: u16, version: u16) -> bool {
        let actual = [u16::from(class), vendor, product, version];
        self.0
            .iter()
            .find(|(f, _)| f.iter().zip(actual).all(|(f, v)| f.is_none_or(|n| n == v)))
            .is_some_and(|(_, a)| *a)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_rules_deny_unmatched_and_explicitly_blocked_interfaces() {
        let f: UsbFilter = "0x03,-1,-1,-1,0|-1,0x1234,42,0x0100,1".parse().unwrap();
        assert!(!f.allows(3, 0x1234, 42, 256));
        assert!(f.allows(8, 0x1234, 42, 256));
        assert!(!f.allows(8, 0x1234, 42, 257));
        assert!("256,-1,-1,-1,1".parse::<UsbFilter>().is_err());
    }
}
