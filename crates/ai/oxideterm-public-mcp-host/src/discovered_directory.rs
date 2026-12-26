use super::*;
use oxideterm_discovery::DirectorySourceSnapshot;
use oxideterm_public_mcp::{DirectoryCursor, DiscoveryTargetRef, calls::BrowseConnectionsArgs};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

const MAX_REFS: usize = 4096;
const MAX_CURSORS: usize = 32;

#[derive(Default)]
pub(crate) struct DirectoryHandles {
    targets: HashMap<DiscoveryTargetRef, (DiscoveredTargetBinding, u64)>,
    references: HashMap<u128, DiscoveryTargetRef>,
    order: std::collections::BTreeMap<u64, DiscoveryTargetRef>,
    serial: u64,
    query: Option<Arc<QueryPage>>,
    cursors: VecDeque<(DirectoryCursor, [u8; 32], usize)>,
}

struct QueryPage {
    origin: Option<oxideterm_public_mcp::calls::ConnectionDirectoryOrigin>,
    query: String,
    types: Vec<String>,
    versions: Vec<std::sync::Weak<[DiscoveredTargetBinding]>>,
    saved: Vec<PublicConnectionDirectoryEntry>,
    rows: Vec<Row>,
    fingerprint: [u8; 32],
}

impl PublicMcpHost {
    pub fn resolve_discovery_target(
        &self,
        client: &ClientRef,
        target: &DiscoveryTargetRef,
    ) -> Option<DiscoveredTargetBinding> {
        let directory = self.discovery_directories.lock().get(client)?.clone();
        directory
            .lock()
            .targets
            .get(target)
            .filter(|(binding, _)| binding.is_current())
            .map(|(binding, _)| binding.clone())
    }
}

impl DirectoryHandles {
    fn issue(&mut self, target: DiscoveredTargetBinding) -> DiscoveryTargetRef {
        let incarnation = target.incarnation.as_u128();
        let reference = self
            .references
            .get(&incarnation)
            .cloned()
            .unwrap_or_default();
        if let Some((_, position)) = self.targets.remove(&reference) {
            self.order.remove(&position);
        } else if self.targets.len() == MAX_REFS
            && let Some((_, old)) = self.order.pop_first()
            && let Some((binding, _)) = self.targets.remove(&old)
        {
            self.references.remove(&binding.incarnation.as_u128());
        }
        self.serial = self.serial.wrapping_add(1);
        self.order.insert(self.serial, reference.clone());
        self.references.insert(incarnation, reference.clone());
        self.targets
            .insert(reference.clone(), (target, self.serial));
        reference
    }

    fn continuation(&mut self, fingerprint: [u8; 32], offset: usize) -> DirectoryCursor {
        if let Some((cursor, _, _)) = self
            .cursors
            .iter()
            .find(|(_, f, i)| *f == fingerprint && *i == offset)
        {
            return cursor.clone();
        }
        if self.cursors.len() == MAX_CURSORS {
            self.cursors.pop_front();
        }
        let cursor = DirectoryCursor::new();
        self.cursors
            .push_back((cursor.clone(), fingerprint, offset));
        cursor
    }
}

enum Row {
    Saved(PublicConnectionDirectoryEntry),
    Discovered(DiscoveredTargetBinding),
}

// A provider controls every display string. Project it before filtering as queries can
// otherwise probe values that never appear in a directory response.
fn display_text(raw: &str) -> String {
    let cleaned = zeroize::Zeroizing::new(
        raw.chars()
            .filter(|c| c.is_whitespace() || !c.is_control())
            .collect::<String>(),
    );
    let redacted = oxideterm_audit::redact(&cleaned);
    let mut text = String::new();
    for word in redacted.split_whitespace() {
        if !text.is_empty() && text.len() < 128 {
            text.push(' ');
        }
        let word = if word.contains("://") { "[URI]" } else { word };
        for ch in word.chars() {
            if text.len() + ch.len_utf8() > 128 {
                return text;
            }
            text.push(ch);
        }
    }
    text
}

impl Row {
    fn key(&self) -> (&str, &str, &str, &str) {
        match self {
            Row::Saved(s) => (&s.name, "", "", s.connection_ref.as_str()),
            Row::Discovered(d) => (&d.label, &d.source_name, &d.source_id, &d.target_id),
        }
    }
}

pub(super) fn page(
    handles: &Mutex<DirectoryHandles>,
    args: &BrowseConnectionsArgs,
    saved: Vec<PublicConnectionDirectoryEntry>,
    sources: Vec<DirectorySourceSnapshot>,
) -> Result<serde_json::Value, String> {
    let query = args
        .query
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let mut types = args
        .connection_types
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .collect::<Vec<_>>();
    types.sort_unstable();
    types.dedup();
    let versions: Vec<_> = sources
        .iter()
        .filter(|s| !s.targets.is_empty())
        .map(|s| Arc::downgrade(&s.targets))
        .collect();
    let cached = handles.lock().query.clone().filter(|page| {
        page.origin == args.origin
            && page.types == types
            && page.query == query
            && page.saved == saved
            && page.versions.len() == versions.len()
            && page
                .versions
                .iter()
                .zip(&versions)
                .all(|(a, b)| a.ptr_eq(b))
    });
    let mut rows: Vec<_> = Vec::new();
    let mut states = Vec::new();
    for source in sources {
        let status = if !source.available {
            "unavailable"
        } else if source.refreshing {
            "loading"
        } else if source.failed {
            "failed"
        } else if source.complete {
            "ready"
        } else {
            "loading"
        };
        states.push(json!({"source": display_text(&source.name), "status": status, "has_complete_snapshot": source.complete}));
        // Transport is negotiated during prepareOpen; the listing cannot promise SSH.
        if cached.is_none() && types.is_empty() {
            rows.extend(
                source
                    .targets
                    .iter()
                    .map(|target| {
                        let mut t = target.clone();
                        t.label = display_text(&t.label);
                        t.source_name = display_text(&t.source_name);
                        t.group_paths.truncate(16);
                        for path in &mut t.group_paths {
                            path.truncate(8);
                            for segment in path {
                                *segment = display_text(segment);
                            }
                        }
                        t
                    })
                    .filter(|t| {
                        query.is_empty()
                            || std::iter::once(&t.label)
                                .chain(std::iter::once(&t.source_name))
                                .chain(t.group_paths.iter().flatten())
                                .any(|s| s.to_lowercase().contains(&query))
                    })
                    .map(Row::Discovered),
            );
        }
    }
    let page = if let Some(page) = cached {
        page
    } else {
        rows.extend(saved.iter().cloned().map(Row::Saved));
        rows.sort_unstable_by(|a, b| a.key().cmp(&b.key()));
        let mut digest = Sha256::new();
        digest.update(serde_json::to_vec(&(format!("{:?}", args.origin), &query, &types)).unwrap());
        for row in &rows {
            digest.update(serde_json::to_vec(&row.key()).unwrap());
            if let Row::Discovered(target) = row {
                digest.update(target.incarnation.as_bytes());
            }
        }
        let fingerprint: [u8; 32] = digest.finalize().into();
        let page = Arc::new(QueryPage {
            origin: args.origin,
            query,
            types: types.clone(),
            versions,
            saved,
            rows,
            fingerprint,
        });
        handles.lock().query = Some(page.clone());
        page
    };
    let rows = &page.rows;
    let fingerprint = page.fingerprint;
    let mut handles = handles.lock();
    let offset = match &args.cursor {
        Some(cursor) => handles
            .cursors
            .iter()
            .find(|(c, f, _)| c == cursor && *f == fingerprint)
            .map(|(_, _, offset)| *offset)
            .ok_or("The directory changed or the cursor is unavailable; repeat the search")?,
        None => 0,
    };
    let limit = args.limit.unwrap_or(200) as usize;
    let end = (offset + limit).min(rows.len());
    let next_cursor = (end < rows.len()).then(|| handles.continuation(fingerprint, end));
    let mut connections = Vec::new();
    let mut targets = Vec::new();
    for row in rows.iter().skip(offset).take(limit) {
        match row {
            Row::Saved(s) => connections.push(s),
            Row::Discovered(t) => {
                if !t.is_current() {
                    return Err("The discovery target changed; repeat the search".into());
                }
                let mut value =
                    json!({"name": t.label, "source": t.source_name, "group_paths": t.group_paths});
                value["target_ref"] = json!(handles.issue(t.clone()));
                targets.push(value);
            }
        }
    }
    Ok(
        json!({"connections": connections, "discovered_targets": targets, "sources": states,
        "next_cursor": next_cursor, "discovered_targets_excluded_by_type": !types.is_empty() && args.origin != Some(oxideterm_public_mcp::calls::ConnectionDirectoryOrigin::Saved)}),
    )
}
