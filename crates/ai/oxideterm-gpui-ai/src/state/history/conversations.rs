use super::*;
use oxideterm_ai::{ConversationSearchHit, ConversationSearchQuery};

pub const CONVERSATION_PAGE_SIZE: usize = 50;

#[derive(Default)]
pub struct ConversationSearchState {
    pub query: String,
    pub loading: bool,
    pub failed: bool,
    pub hits: Vec<ConversationSearchHit>,
    pub active: bool,
    pub(super) epoch: u64,
    filters: ConversationSearchQuery,
    task: Option<crate::bridge::HostTask>,
}

impl Drop for ConversationSearchState {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

fn markdown_export(conversation: &AiConversation) -> (String, String) {
    let title = oxideterm_ai::sanitize_for_persistence(&conversation.title);
    let stem: String = title
        .chars()
        .filter(|c| !c.is_control() && !r#"/\:*?"<>|"#.contains(*c))
        .take(60)
        .collect();
    let stem = stem.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let stem = if stem.is_empty() {
        "conversation"
    } else {
        stem
    };
    (
        format!("{stem}.md"),
        oxideterm_ai::format_conversation_markdown(conversation),
    )
}

#[derive(Default)]
pub struct ConversationListPage {
    pub initialized: bool,
    pub has_more: bool,
    pub failed: bool,
    cursor: Option<(i64, String)>,
    task: Option<crate::bridge::HostTask>,
}

impl ConversationListPage {
    pub fn loading(&self) -> bool {
        self.task.is_some()
    }

    fn advance(&mut self, heads: &[oxideterm_ai::ConversationHead]) {
        self.initialized = true;
        self.failed = false;
        self.has_more = heads.len() > CONVERSATION_PAGE_SIZE;
        if let Some(head) = heads.iter().take(CONVERSATION_PAGE_SIZE).next_back() {
            self.cursor = Some((
                head.conversation.updated_at_ms,
                head.conversation.id.clone(),
            ));
        }
    }
}

impl Drop for ConversationListPage {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl AiWorkspaceEntity {
    pub fn conversation_search_state(&self) -> &ConversationSearchState {
        &self.history.conversation_search
    }

    pub fn clear_conversation_search(&mut self) {
        let search = &mut self.history.conversation_search;
        search.epoch += 1;
        search.task.take();
        search.query.clear();
        search.hits.clear();
        search.loading = false;
        search.failed = false;
        search.active = false;
        search.filters = Default::default();
        self.chat_ui.conversation_search_query.clear();
    }

    pub fn request_conversation_search(&mut self, query: ConversationSearchQuery) {
        self.clear_conversation_search();
        if self.history.quitting {
            return;
        }
        let reader = self.history_reader();
        let search = &mut self.history.conversation_search;
        search.active = true;
        search.query.clone_from(&query.text);
        self.chat_ui
            .conversation_search_query
            .clone_from(&query.text);
        search.filters = query.clone();
        let Some(store) = reader else {
            search.hits = oxideterm_ai::search_in_memory_conversations(
                &self.conversation_state.conversations,
                &query,
            );
            return;
        };
        let generation = self.history.generation;
        let epoch = search.epoch;
        let sender = self.history.sender.clone();
        let wake = self.history.wake.clone();
        search.loading = true;
        search.task = Some(store.search_conversations(
            query,
            Box::new(move |result| {
                let _ = sender.send(Delivery::SearchResults(
                    generation,
                    epoch,
                    result.map_err(|_| ()),
                ));
                wake.mark();
            }),
        ));
    }

    pub(super) fn apply_conversation_search(
        &mut self,
        result: Result<Vec<ConversationSearchHit>, ()>,
    ) {
        let search = &mut self.history.conversation_search;
        search.task.take();
        search.loading = false;
        match result {
            Ok(hits) => {
                search.hits = hits;
                self.reconcile_conversation_search();
            }
            Err(()) => search.failed = true,
        }
    }

    // Pending local mutations take precedence over the reader's earlier snapshot.
    pub(in crate::state) fn reconcile_conversation_search(&mut self) {
        let search = &mut self.history.conversation_search;
        if search.hits.is_empty() {
            return;
        }
        let known: HashMap<_, _> = self
            .conversation_state
            .conversations
            .iter()
            .map(|c| (c.id.as_str(), c))
            .collect();
        search.hits.retain_mut(|hit| {
            let id = &hit.head.conversation.id;
            if self.history.deleted_conversations.contains(id) {
                return false;
            }
            if let Some(item) = known.get(id.as_str()) {
                hit.head.conversation = item.metadata_only();
            }
            search.filters.includes(&hit.head.conversation)
        });
        ConversationSearchHit::sort(&mut search.hits);
    }

    // A result may be outside both paged lists. Import only heads the user acts on.
    pub(in crate::state) fn include_search_heads(&mut self, ids: &HashSet<&str>) {
        if self.history.conversation_search.hits.is_empty() {
            return;
        }
        let mut missing = ids.clone();
        for conversation in &self.conversation_state.conversations {
            missing.remove(conversation.id.as_str());
        }
        for hit in &self.history.conversation_search.hits {
            let id = &hit.head.conversation.id;
            if missing.remove(id.as_str()) {
                self.history
                    .branches
                    .insert(id.clone(), hit.head.active_branch.clone());
                self.conversation_state
                    .conversations
                    .push(hit.head.conversation.clone());
            }
        }
    }

    pub fn request_conversation_markdown_export(
        &self,
        id: &str,
        on_ready: Box<dyn FnOnce(Result<(String, String), ()>) + Send>,
    ) -> Option<crate::bridge::HostTask> {
        let Some(reader) = self.history_reader() else {
            on_ready(
                self.conversation_state
                    .conversations
                    .iter()
                    .find(|c| c.id == id)
                    .map(markdown_export)
                    .ok_or(()),
            );
            return None;
        };
        let branch = self
            .history
            .branches
            .get(id)
            .cloned()
            .or_else(|| {
                self.conversation_search_state()
                    .hits
                    .iter()
                    .find(|hit| hit.head.conversation.id == id)
                    .map(|hit| hit.head.active_branch.clone())
            })
            .unwrap_or_else(|| "main".into());
        Some(reader.export_conversation(
            id.to_owned(),
            branch,
            Box::new(move |result| {
                on_ready(result.as_ref().map(markdown_export).map_err(|_| ()));
            }),
        ))
    }

    pub fn conversation_list_page(&self, archived: bool) -> &ConversationListPage {
        &self.history.conversation_lists[usize::from(archived)]
    }

    pub fn request_conversation_list_page(&mut self, archived: bool) {
        let Some(store) = self.history_reader() else {
            return;
        };
        let page = &mut self.history.conversation_lists[usize::from(archived)];
        if page.loading() || (page.initialized && !page.has_more) || self.history.quitting {
            return;
        }
        let cursor = page.cursor.clone();
        let generation = self.history.generation;
        let epoch = self.history.conversation_list_epoch;
        let sender = self.history.sender.clone();
        let wake = self.history.wake.clone();
        page.failed = false;
        page.task = Some(store.conversations(
            archived,
            cursor,
            CONVERSATION_PAGE_SIZE + 1,
            Box::new(move |result| {
                let _ = sender.send(Delivery::Conversations(
                    generation,
                    epoch,
                    archived,
                    result.map_err(|_| ()),
                ));
                wake.mark();
            }),
        ));
    }

    pub(super) fn initialize_conversation_list(
        &mut self,
        heads: &mut Vec<oxideterm_ai::ConversationHead>,
    ) {
        self.history.conversation_lists = Default::default();
        self.history.conversation_lists[0].advance(heads);
        self.clear_conversation_search();
        heads.truncate(CONVERSATION_PAGE_SIZE);
        self.history.deleted_conversations.clear();
    }

    pub(super) fn apply_conversation_list(
        &mut self,
        archived: bool,
        result: Result<Vec<oxideterm_ai::ConversationHead>, ()>,
    ) {
        let page = &mut self.history.conversation_lists[usize::from(archived)];
        page.task.take();
        let Ok(mut heads) = result else {
            page.failed = true;
            return;
        };
        page.advance(&heads);
        heads.truncate(CONVERSATION_PAGE_SIZE);
        let mut known: std::collections::HashSet<_> = self
            .conversation_state
            .conversations
            .iter()
            .map(|item| item.id.clone())
            .collect();
        for head in heads {
            let id = &head.conversation.id;
            // Local edits and deletions can precede this snapshot's delivery.
            if self.history.deleted_conversations.contains(id) || !known.insert(id.clone()) {
                continue;
            }
            self.history.branches.insert(id.clone(), head.active_branch);
            self.conversation_state
                .conversations
                .push(head.conversation);
        }
    }

    pub fn reset_conversation_lists_after_clear(&mut self) {
        self.clear_conversation_search();
        self.clear_conversation_selection();
        self.history.conversation_list_epoch += 1;
        self.history.conversation_lists = Default::default();
        for page in &mut self.history.conversation_lists {
            page.initialized = true;
        }
    }
}
