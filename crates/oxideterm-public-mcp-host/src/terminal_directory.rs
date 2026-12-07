use super::*;
use oxideterm_public_mcp::{DirectoryCursor, TerminalInputState, calls::BrowseTerminalsArgs};
use std::hash::{DefaultHasher, Hash, Hasher};

pub struct VisibleTerminal {
    pub session_id: TerminalSessionId,
    pub session: PublicMcpTerminalSession,
    pub title: String,
    pub transport: &'static str,
    pub window: usize,
    pub tab: usize,
    pub pane: usize,
    pub creator: Option<ClientRef>,
}

impl PublicMcpHost {
    pub fn observable_terminal(
        &self,
        client: &ClientRef,
        id: &TerminalRef,
    ) -> Option<PublicMcpTerminalRecord> {
        let record = self
            .terminals
            .lock()
            .get(id)
            .filter(|record| &record.client_ref == client)
            .cloned()?;
        if record.borrowed_backend.is_some() && !self.allows_user_terminals(client) {
            return None;
        }
        Some(record)
    }

    pub fn allows_user_terminals(&self, client: &ClientRef) -> bool {
        self.state.clients.get(client).is_some_and(|c| {
            c.enabled
                && c.include_user_terminals
                && c.tool_groups.contains(&ToolGroup::TerminalObserve)
        })
    }

    pub fn release_borrowed_terminal(
        &self,
        client: &ClientRef,
        id: &TerminalRef,
    ) -> Result<(), &'static str> {
        let mut history = self.history.lock();
        let mut records = self.terminals.lock();
        if let Some(r) = records.get(id).filter(|r| &r.client_ref == client) {
            if r.borrowed_backend.is_none() {
                return Err("Only a borrowed terminal reference can be released");
            }
            r.backend_lifetime.cancel();
            records.remove(id);
            history.revoke_terminal(id, false);
            self.state.approvals.revoke_terminal_input(client, id);
        }
        Ok(())
    }

    pub fn terminal_input_observation(
        &self,
        client: &ClientRef,
        id: &TerminalRef,
        stamp: [u64; 4],
    ) -> Option<TerminalInputState> {
        let policy = self.state.clients.get(client)?;
        if !policy.enabled
            || !policy.include_user_terminals
            || ![ToolGroup::TerminalInput, ToolGroup::TerminalObserve]
                .iter()
                .all(|g| policy.tool_groups.contains(g))
        {
            return None;
        }
        let mut records = self.terminals.lock();
        let r = records
            .get_mut(id)
            .filter(|r| &r.client_ref == client && r.borrowed_backend.is_some())?;
        if let Some((token, previous)) = &r.input_state
            && *previous == stamp
        {
            return Some(token.clone());
        }
        let token = TerminalInputState::new();
        r.input_state = Some((token.clone(), stamp));
        Some(token)
    }

    pub fn clear_borrowed_input_states(&self, client: &ClientRef) {
        for r in self
            .terminals
            .lock()
            .values_mut()
            .filter(|r| &r.client_ref == client)
        {
            r.input_state = None;
        }
    }

    pub fn browse_visible_terminals(
        &mut self,
        client: &ClientRef,
        args: &BrowseTerminalsArgs,
        rows: Vec<VisibleTerminal>,
    ) -> Result<serde_json::Value, &'static str> {
        let include_user = self.allows_user_terminals(client);
        let query = args.query.as_deref().unwrap_or("").trim().to_lowercase();
        let mut records = self.terminals.lock();
        let stale: Vec<_> = records
            .iter()
            .filter(|(_, r)| r.borrowed_backend.is_some() && r.backend_lifetime.is_cancelled())
            .map(|(id, r)| (id.clone(), r.client_ref.clone()))
            .collect();
        if !stale.is_empty() {
            drop(records);
            for (id, owner) in stale {
                let _ = self.release_borrowed_terminal(&owner, &id);
            }
            records = self.terminals.lock();
        }
        let owned: HashMap<_, _> = records
            .iter()
            .filter(|(_, r)| &r.client_ref == client && r.borrowed_backend.is_none())
            .map(|(id, r)| (r.session_id, id.clone()))
            .collect();
        let rows: Vec<_> = rows
            .into_iter()
            .filter(|r| match &r.creator {
                Some(c) => c == client && owned.contains_key(&r.session_id),
                None => include_user,
            })
            .filter(|r| r.title.to_lowercase().contains(&query) || r.transport.contains(&query))
            .collect();
        let limit = usize::from(args.limit.unwrap_or(100));
        let mut hash = DefaultHasher::new();
        (include_user, &query, limit).hash(&mut hash);
        for r in &rows {
            (
                r.session_id,
                &r.title,
                r.window,
                r.tab,
                r.pane,
                Arc::as_ptr(&r.session),
            )
                .hash(&mut hash);
        }
        let version = hash.finish();
        let start = match &args.cursor {
            Some(c) => self
                .terminal_pages
                .get(client)
                .filter(|(id, v, _)| id == c && *v == version)
                .map(|(_, _, s)| *s)
                .ok_or("Terminal list changed; restart the query")?,
            None => 0,
        };
        let end = start.saturating_add(limit).min(rows.len());
        // Reject a full page atomically so no unreachable handles consume the remaining quota.
        let page_rows = &rows[start..end];
        let new_refs = page_rows
            .iter()
            .filter(|row| {
                row.creator.is_none()
                    && !records.values().any(|r| {
                        &r.client_ref == client
                            && r.session_id == row.session_id
                            && r.borrowed_backend
                                .as_ref()
                                .is_some_and(|w| w.ptr_eq(&Arc::downgrade(&row.session)))
                    })
            })
            .count();
        if new_refs > 0
            && (records
                .values()
                .filter(|r| r.borrowed_backend.is_some())
                .count()
                + new_refs
                > 4096
                || records
                    .values()
                    .filter(|r| &r.client_ref == client && r.borrowed_backend.is_some())
                    .count()
                    + new_refs
                    > 512)
        {
            return Err("Release borrowed terminal references before browsing more panes");
        }
        let mut page = Vec::with_capacity(page_rows.len());
        for row in page_rows {
            let (id, origin) = if row.creator.is_some() {
                (owned[&row.session_id].clone(), "client")
            } else {
                let weak = Arc::downgrade(&row.session);
                let existing = records
                    .iter()
                    .find(|(_, r)| {
                        &r.client_ref == client
                            && r.session_id == row.session_id
                            && r.borrowed_backend.as_ref().is_some_and(|w| w.ptr_eq(&weak))
                    })
                    .map(|(id, _)| id.clone());
                let id = if let Some(id) = existing {
                    id
                } else {
                    let id = TerminalRef::new();
                    records.insert(
                        id.clone(),
                        PublicMcpTerminalRecord {
                            backend_lifetime: row.session.lock().backend_lifetime(),
                            client_ref: client.clone(),
                            session_id: row.session_id,
                            title: row.title.clone(),
                            transport: row.transport,
                            node_ref: None,
                            borrowed_backend: Some(weak),
                            discovered: false,
                            input_state: None,
                        },
                    );
                    id
                };
                (id, "user")
            };
            page.push(json!({"terminal_ref":id,"name":row.title,"origin":origin,"transport":row.transport,"window":row.window,"tab":row.tab,"pane":row.pane}));
        }
        let cursor = (end < rows.len()).then(DirectoryCursor::new);
        if let Some(c) = &cursor {
            self.terminal_pages
                .insert(client.clone(), (c.clone(), version, end));
        } else {
            self.terminal_pages.remove(client);
        }
        Ok(
            json!({"scope":if include_user {"client_and_user"} else {"client_only"},"terminals":page,"next_cursor":cursor}),
        )
    }
}
