use super::export::{invalid, password_field};
use super::*;

// Values may include passwords or command arguments. Keep them scoped to a single file.
#[derive(Default)]
pub(super) struct Element {
    pub tag: String,
    pub text: Zeroizing<String>,
    pub(super) attributes: Vec<(String, Zeroizing<String>)>,
    pub children: Vec<Element>,
}

impl Element {
    pub fn value(&self) -> &str {
        self.text.trim()
    }

    fn fields(&self) -> impl Iterator<Item = (&str, &str)> {
        self.attributes
            .iter()
            .map(|(k, v)| (k.as_str(), v.trim()))
            .chain(self.children.iter().map(|c| (c.tag.as_str(), c.value())))
    }
    pub fn get(&self, keys: &[&str]) -> &str {
        keys.iter()
            .find_map(|key| {
                self.fields()
                    .find(|(k, v)| k.eq_ignore_ascii_case(key) && !v.is_empty())
                    .map(|(_, v)| v)
            })
            .unwrap_or("")
    }
    pub fn password(&self) -> bool {
        self.fields()
            .any(|(k, v)| password_field(k) && !v.is_empty())
    }

    // A plist dictionary alternates keys and values, unlike ordinary XML fields.
    pub fn pairs(&self) -> impl Iterator<Item = (&str, &Element)> {
        self.children.chunks_exact(2).map(|p| (p[0].value(), &p[1]))
    }
    pub fn property(&self, keys: &[&str]) -> &str {
        keys.iter()
            .find_map(|key| {
                self.pairs()
                    .find(|(k, v)| {
                        k.eq_ignore_ascii_case(key)
                            && matches!(v.tag.as_str(), "string" | "integer")
                            && !v.value().is_empty()
                    })
                    .map(|(_, v)| v.value())
            })
            .unwrap_or("")
    }
    pub fn plist_password(&self) -> bool {
        self.pairs()
            .any(|(k, v)| password_field(k) && (!v.value().is_empty() || !v.children.is_empty()))
    }
}

pub(super) fn read(path: &Path) -> Result<Element, ConnectionImportError> {
    let text = read_sensitive_text_file(path)?;
    parse(&text).ok_or_else(|| invalid(path, "Invalid XML export"))
}

pub(super) fn plist(path: &Path) -> Result<Element, ConnectionImportError> {
    let mut root = read(path)?;
    if root.tag != "plist" || root.children.len() != 1 {
        return Err(invalid(path, "Expected an XML property list"));
    }
    Ok(root.children.remove(0))
}

pub(super) fn parse(text: &str) -> Option<Element> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = vec![Element::default()];
    loop {
        match reader.read_event().ok()? {
            Event::Start(start) => {
                if stack.len() > 128 {
                    return None;
                }
                let mut node = Element {
                    tag: std::str::from_utf8(start.local_name().as_ref())
                        .ok()?
                        .to_owned(),
                    ..Default::default()
                };
                for attr in start.attributes() {
                    let attr = attr.ok()?;
                    let key = std::str::from_utf8(attr.key.as_ref()).ok()?.to_owned();
                    let value = attr.decode_and_unescape_value(reader.decoder()).ok()?;
                    node.attributes
                        .push((key, Zeroizing::new(value.into_owned())));
                }
                stack.push(node);
            }
            Event::End(_) => {
                let node = stack.pop()?;
                if node.tag == "dict"
                    && (node.children.len() % 2 != 0
                        || node.children.iter().step_by(2).any(|k| k.tag != "key"))
                {
                    return None;
                }
                stack.last_mut()?.children.push(node);
            }
            Event::Text(t) => stack.last_mut()?.text.push_str(&t.xml_content().ok()?),
            Event::CData(t) => stack.last_mut()?.text.push_str(&t.decode().ok()?),
            Event::GeneralRef(r) => {
                let target = &mut stack.last_mut()?.text;
                if let Some(c) = r.resolve_char_ref().ok()? {
                    target.push(c)
                } else {
                    target.push_str(quick_xml::escape::resolve_xml_entity(&r.decode().ok()?)?)
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return None;
    }
    let mut root = stack.pop()?;
    if !root.value().is_empty() || root.children.len() != 1 {
        return None;
    }
    root.children.pop()
}
