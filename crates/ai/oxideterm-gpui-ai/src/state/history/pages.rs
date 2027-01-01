use super::*;
use oxideterm_ai::{HistoryMessageView, MessageDescriptor, MessagePage};

const WINDOW_MESSAGES: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum HistoryViewOwner {
    Main(String),
    Archive(String, String),
    Agent(String, oxideterm_ai::agent::AgentRunId),
}
impl HistoryViewOwner {
    pub fn conversation(&self) -> &str {
        match self {
            Self::Main(id) | Self::Archive(id, _) | Self::Agent(id, _) => id,
        }
    }
}

#[derive(Default)]
pub struct HistoryPageState {
    pub branch: String,
    pub ordered: Vec<String>,
    pub descriptions: HashMap<String, MessageDescriptor>,
    pub before: Option<HistoryCursor>,
    pub after: Option<HistoryCursor>,
    pub loading: bool,
    pub failed: bool,
    pub bodies: HashMap<String, std::sync::Weak<HistoryMessageView>>,
    body_leases: HashMap<String, Arc<HistoryMessageView>>,
    visible_bodies: HashSet<String>,
    body_cleanup_scheduled: bool,
    pub body_errors: HashSet<String>,
    pub body_revisions: HashMap<String, u64>,
    body_tokens: HashMap<String, u64>,
    sections: HashMap<String, u64>,
    pub(crate) collapsed: HashSet<String>,
    pub(crate) body_tasks: HashMap<String, crate::bridge::HostTask>,
    anchor: Option<(String, gpui::Pixels)>,
}

impl Drop for HistoryPageState {
    fn drop(&mut self) {
        for (_, task) in self.body_tasks.drain() {
            task.abort();
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum PageDirection {
    Initial,
    Around(u64),
    Older,
    Newer,
}

pub(super) struct PageDelivery {
    generation: u64,
    id: String,
    branch: String,
    direction: PageDirection,
    result: Result<MessagePage, ()>,
}

pub(super) struct BodyDelivery {
    generation: u64,
    owner: HistoryViewOwner,
    storage_id: String,
    message: String,
    revision: u64,
    token: u64,
    result: Result<Arc<HistoryMessageView>, ()>,
}

impl AiWorkspaceEntity {
    pub fn history_view(&self, owner: &HistoryViewOwner) -> Option<&HistoryPageState> {
        match owner {
            HistoryViewOwner::Main(id) => self.history.pages.get(id),
            _ => self.history.auxiliary_pages.get(owner),
        }
    }
    fn history_view_mut(&mut self, owner: &HistoryViewOwner) -> Option<&mut HistoryPageState> {
        match owner {
            HistoryViewOwner::Main(id) => self.history.pages.get_mut(id),
            _ => self.history.auxiliary_pages.get_mut(owner),
        }
    }

    pub(super) fn refresh_history_page(&mut self, id: String) {
        let top = self.chat_ui.message_list_state.logical_scroll_top();
        let sequence = self.history.pages.get(&id).and_then(|page| {
            let headers = usize::from(page.before.is_some())
                + usize::from(self.chat_ui.context_trim_notice_count.is_some());
            self.conversation_state
                .active_conversation()
                .and_then(|conversation| {
                    conversation
                        .messages
                        .get(top.item_ix.saturating_sub(headers))
                })
                .and_then(|message| page.descriptions.get(&message.id))
                .map(|description| description.sequence)
        });
        let direction = if self.chat_ui.message_list_state.is_following_tail() {
            PageDirection::Initial
        } else {
            sequence
                .map(PageDirection::Around)
                .unwrap_or(PageDirection::Initial)
        };
        self.load_history_page(id, direction);
    }

    pub fn request_visible_history_page(
        &mut self,
        conversation: String,
        older: bool,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity();
        // GPUI holds ListState mutably while rendering a row; even a follow-state read must wait.
        cx.defer(move |cx| {
            entity.update(cx, |ai, _| {
                if ai.conversation_state.active_conversation_id.as_deref() == Some(&conversation)
                    && !ai.chat_ui.message_list_state.is_following_tail()
                    && ai
                        .history
                        .pages
                        .get(&conversation)
                        .is_some_and(|page| !page.loading && !page.failed)
                {
                    ai.request_history_page(conversation, older);
                }
            });
        });
    }

    pub fn request_history_page(&mut self, id: String, older: bool) {
        self.load_history_page(
            id,
            if older {
                PageDirection::Older
            } else {
                PageDirection::Newer
            },
        );
    }

    pub(super) fn load_history_page(&mut self, id: String, direction: PageDirection) {
        if self.history.quitting {
            return;
        }
        let Some(store) = self.history_reader() else {
            return;
        };
        let initial = matches!(direction, PageDirection::Initial | PageDirection::Around(_));
        if initial && self.history_has_unsaved_messages(&id) {
            return;
        }
        let page = self.history.pages.entry(id.clone()).or_default();
        if page.loading && !initial {
            return;
        }
        if initial {
            for (_, task) in page.body_tasks.drain() {
                task.abort();
            }
            page.body_errors.clear();
        }
        use crate::bridge::history::MessageWindow;
        let window = match direction {
            PageDirection::Initial => MessageWindow::Latest,
            PageDirection::Around(sequence) => MessageWindow::Around(sequence),
            PageDirection::Older => match page.before.clone() {
                Some(cursor) => MessageWindow::Older(cursor),
                None => return,
            },
            PageDirection::Newer => match page.after.clone() {
                Some(cursor) => MessageWindow::Newer(cursor),
                None => return,
            },
        };
        page.loading = true;
        page.failed = false;
        if let Some(task) = self.history.load.take() {
            task.abort();
        }
        self.history.page_generation += 1;
        let generation = self.history.page_generation;
        let expected_branch = self
            .history
            .branches
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "main".into());
        let sender = self.history.sender.clone();
        let wake = self.history.wake.clone();
        self.history.load = Some(store.messages(
            id.clone(),
            expected_branch,
            window,
            Box::new(move |result| {
                let (branch, result) = match result {
                    Ok((branch, page)) => (branch, Ok(page)),
                    Err(_) => (String::new(), Err(())),
                };
                let _ = sender.send(Delivery::Page(PageDelivery {
                    generation,
                    id,
                    branch,
                    direction,
                    result,
                }));
                wake.mark();
            }),
        ));
    }

    pub(super) fn apply_history_page(&mut self, delivery: PageDelivery) {
        if delivery.generation != self.history.page_generation
            || self.conversation_state.active_conversation_id.as_deref() != Some(&delivery.id)
        {
            return;
        }
        self.history.load.take();
        let page = self.history.pages.entry(delivery.id.clone()).or_default();
        page.loading = false;
        let Ok(incoming) = delivery.result else {
            page.failed = true;
            if matches!(
                delivery.direction,
                PageDirection::Older | PageDirection::Newer
            ) {
                let top = self.chat_ui.message_list_state.logical_scroll_top();
                let headers = usize::from(page.before.is_some())
                    + usize::from(self.chat_ui.context_trim_notice_count.is_some());
                let sequence = self
                    .conversation_state
                    .active_conversation()
                    .and_then(|conversation| {
                        conversation
                            .messages
                            .get(top.item_ix.saturating_sub(headers))
                    })
                    .and_then(|message| page.descriptions.get(&message.id))
                    .map(|description| description.sequence);
                if let Some(sequence) = sequence {
                    self.load_history_page(delivery.id, PageDirection::Around(sequence));
                }
            }
            return;
        };
        page.branch = delivery.branch.clone();
        let initial = matches!(delivery.direction, PageDirection::Initial);
        let fresh = matches!(
            delivery.direction,
            PageDirection::Initial | PageDirection::Around(_)
        );
        let Some(conversation) = self
            .conversation_state
            .conversations
            .iter_mut()
            .find(|conversation| conversation.id == delivery.id)
        else {
            return;
        };
        if !initial {
            let top = self.chat_ui.message_list_state.logical_scroll_top();
            let headers = usize::from(page.before.is_some())
                + usize::from(self.chat_ui.context_trim_notice_count.is_some());
            if let Some(message) = conversation
                .messages
                .get(top.item_ix.saturating_sub(headers))
            {
                page.anchor = Some((message.id.clone(), top.offset_in_item));
            }
        }
        if fresh {
            let unchanged = incoming
                .messages
                .iter()
                .filter(|description| {
                    page.descriptions.get(&description.id).is_some_and(|old| {
                        old.storage_id == description.storage_id
                            && old.revision == description.revision
                    })
                })
                .map(|description| description.id.clone())
                .collect::<HashSet<_>>();
            // Refreshing descriptors must not collapse unchanged, already decoded rows.
            page.bodies.retain(|id, _| unchanged.contains(id));
            page.body_leases.retain(|id, _| unchanged.contains(id));
            page.descriptions.clear();
            page.ordered.clear();
            page.sections.clear();
            page.body_revisions.clear();
            page.body_tokens.clear();
        }
        // Both cursor directions return chronological, non-overlapping slices.
        // Keep the old row objects (including hydrated headers) for the overlap.
        let mut order = Vec::with_capacity(page.ordered.len() + incoming.messages.len());
        if !matches!(delivery.direction, PageDirection::Older) {
            order.append(&mut page.ordered);
        }
        for description in incoming.messages {
            if !page.descriptions.contains_key(&description.id) {
                order.push(description.id.clone());
            }
            page.descriptions
                .insert(description.id.clone(), description);
        }
        order.append(&mut page.ordered);
        match delivery.direction {
            PageDirection::Initial | PageDirection::Around(_) => {
                page.before = incoming.before;
                page.after = incoming.after;
            }
            PageDirection::Older => page.before = incoming.before,
            PageDirection::Newer => page.after = incoming.after,
        }
        if order.len() > WINDOW_MESSAGES {
            let older = matches!(delivery.direction, PageDirection::Older);
            let edge = if older {
                order.truncate(WINDOW_MESSAGES);
                &order[WINDOW_MESSAGES - 1]
            } else {
                order.drain(..order.len() - WINDOW_MESSAGES);
                &order[0]
            };
            let cursor = HistoryCursor {
                conversation_id: delivery.id.clone(),
                branch_id: delivery.branch.clone(),
                revision: incoming.revision,
                before_sequence: page.descriptions[edge].sequence,
            };
            if older {
                page.after = Some(cursor);
            } else {
                page.before = Some(cursor);
            }
        }
        let retained: HashSet<_> = order.iter().collect();
        page.collapsed.retain(|id| retained.contains(id));
        page.bodies.retain(|id, _| retained.contains(id));
        page.body_leases.retain(|id, _| retained.contains(id));
        page.sections.retain(|id, _| retained.contains(id));
        page.body_errors.retain(|id| retained.contains(id));
        page.body_revisions.retain(|id, _| retained.contains(id));
        page.body_tokens.retain(|id, _| retained.contains(id));
        page.body_tasks.retain(|id, _| retained.contains(id));
        let changes = self.history.changes.borrow();
        let pending = changes.messages.get(&delivery.id);
        let is_pending = |id: &str| pending.is_some_and(|messages| messages.contains_key(id));
        let mut live = HashMap::new();
        let mut tail = Vec::new();
        for message in std::mem::take(&mut conversation.messages) {
            if retained.contains(&message.id) {
                if !fresh || message.is_streaming || is_pending(&message.id) {
                    live.insert(message.id.clone(), message);
                }
            } else if is_pending(&message.id)
                || message.is_streaming
                || (!fresh && !page.descriptions.contains_key(&message.id))
            {
                tail.push(message);
            }
        }
        conversation.messages = order
            .iter()
            .map(|id| {
                live.remove(id)
                    .unwrap_or_else(|| preview_message(&page.descriptions[id]))
            })
            .chain(tail)
            .collect();
        page.descriptions.retain(|id, _| retained.contains(id));
        page.ordered = order;
        self.chat_ui
            .message_signature_cache
            .borrow_mut()
            .invalidate_all();
        conversation.messages_loaded = true;
        drop(changes);
        self.history
            .branches
            .insert(delivery.id.clone(), delivery.branch);
        if initial {
            self.reset_chat_message_list();
            self.load_agent_summaries(&delivery.id);
        }
    }

    pub fn restore_history_scroll_anchor(&mut self, id: &str) {
        let Some(page) = self.history.pages.get_mut(id) else {
            return;
        };
        let Some((anchor, offset)) = page.anchor.take() else {
            return;
        };
        let Some(conversation) = self.conversation_state.active_conversation() else {
            return;
        };
        let index = conversation
            .messages
            .iter()
            .position(|message| message.id == anchor)
            .unwrap_or_else(|| conversation.messages.len().saturating_sub(1));
        let headers = usize::from(page.before.is_some())
            + usize::from(self.chat_ui.context_trim_notice_count.is_some());
        self.chat_ui.message_list_state.scroll_to(gpui::ListOffset {
            item_ix: index + headers,
            offset_in_item: offset,
        });
    }

    pub fn live_history_view(
        &self,
        owner: &HistoryViewOwner,
        id: &str,
    ) -> Option<Arc<HistoryMessageView>> {
        if matches!(owner, HistoryViewOwner::Archive(_, _)) {
            return None;
        }
        let message = self.history_message(owner.conversation(), id)?;
        if !message.is_streaming
            && !self.history_message_is_pending(owner.conversation(), id)
            && self
                .history_view(owner)
                .is_some_and(|page| page.descriptions.contains_key(id))
        {
            return None;
        }
        let section = self
            .history_view(owner)
            .and_then(|page| page.sections.get(id).copied());
        let revision = self
            .history
            .changes
            .borrow()
            .messages
            .get(owner.conversation())
            .and_then(|messages| messages.get(id))
            .copied()
            .unwrap_or(self.history.committed);
        oxideterm_ai::live_message_view(message, owner.conversation(), revision, section)
            .map(Arc::new)
            .ok()
    }

    pub fn retain_visible_history_body(
        &mut self,
        owner: HistoryViewOwner,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.history_view_mut(&owner) else {
            return;
        };
        if let Some(body) = page.bodies.get(&message).and_then(std::sync::Weak::upgrade) {
            page.body_leases.insert(message.clone(), body);
        }
        page.visible_bodies.insert(message);
        if page.body_cleanup_scheduled {
            return;
        }
        page.body_cleanup_scheduled = true;
        let entity = cx.entity();
        // Visible bodies may exceed the shared cache budget. Release their UI leases after
        // all rows have rendered so scrolling cannot retain every decoded message.
        cx.defer(move |cx| {
            entity.update(cx, |ai, _| {
                if let Some(page) = ai.history_view_mut(&owner) {
                    page.body_leases
                        .retain(|id, _| page.visible_bodies.contains(id));
                    page.visible_bodies.clear();
                    page.body_cleanup_scheduled = false;
                }
            });
        });
    }

    pub fn request_history_body(
        &mut self,
        conversation: String,
        message: String,
        section: Option<u64>,
        retry: bool,
    ) {
        self.request_history_owned_body(
            HistoryViewOwner::Main(conversation),
            message,
            section,
            retry,
        );
    }

    pub fn request_history_owned_body(
        &mut self,
        owner: HistoryViewOwner,
        message: String,
        section: Option<u64>,
        retry: bool,
    ) {
        if !matches!(owner, HistoryViewOwner::Archive(..))
            && (self
                .history_view(&owner)
                .is_none_or(|p| !p.descriptions.contains_key(&message))
                || self.history_message_is_pending(owner.conversation(), &message))
            && self
                .history_message(owner.conversation(), &message)
                .is_some()
        {
            let page = match &owner {
                HistoryViewOwner::Main(id) => self.history.pages.entry(id.clone()).or_default(),
                _ => self
                    .history
                    .auxiliary_pages
                    .entry(owner.clone())
                    .or_default(),
            };
            if let Some(section) = section {
                page.sections.insert(message.clone(), section);
            }
            *page.body_revisions.entry(message.clone()).or_default() += 1;
            self.chat_ui
                .message_signature_cache
                .borrow_mut()
                .invalidate_message(&message);
            return;
        }
        let Some(store) = self.history_reader() else {
            return;
        };
        let generation = self.history.generation;
        let sender = self.history.sender.clone();
        let wake = self.history.wake.clone();
        let Some(page) = self.history_view_mut(&owner) else {
            return;
        };
        let Some(description) = page.descriptions.get(&message) else {
            return;
        };
        if !retry && (page.body_tasks.contains_key(&message) || page.body_errors.contains(&message))
        {
            return;
        }
        if let Some(task) = page.body_tasks.remove(&message) {
            task.abort();
        }
        page.body_errors.remove(&message);
        page.bodies.remove(&message);
        page.body_leases.remove(&message);
        if retry && section.is_some() {
            page.anchor = Some((message.clone(), gpui::px(0.0)));
        }
        let section = section.or_else(|| page.sections.get(&message).copied());
        let token = page.body_tokens.entry(message.clone()).or_default();
        *token += 1;
        let token = *token;
        let key = message.clone();
        let storage_id = description.storage_id.clone();
        let revision = description.revision;
        let collapsed = matches!(owner, HistoryViewOwner::Main(_)) && !retry && section.is_none();
        if collapsed {
            page.collapsed.insert(message.clone());
        } else {
            page.collapsed.remove(&message);
        }
        let conversation = owner.conversation().to_owned();
        let storage = storage_id.clone();
        let reply: crate::bridge::history::HistoryReply<Arc<HistoryMessageView>> =
            Box::new(move |result| {
                let result = result.map_err(|_| ());
                let _ = sender.send(Delivery::Body(BodyDelivery {
                    generation,
                    owner,
                    storage_id,
                    message,
                    revision,
                    token,
                    result,
                }));
                wake.mark();
            });
        let task = if collapsed {
            store.collapsed_body(conversation, storage, revision, reply)
        } else {
            store.body(conversation, storage, revision, section, reply)
        };
        page.body_tasks.insert(key, task);
    }

    pub(super) fn apply_history_body(&mut self, delivery: BodyDelivery) {
        if delivery.generation != self.history.generation {
            return;
        }
        let Some(page) = self.history_view_mut(&delivery.owner) else {
            return;
        };
        if page.body_tokens.get(&delivery.message) != Some(&delivery.token) {
            return;
        }
        if page
            .descriptions
            .get(&delivery.message)
            .is_none_or(|description| {
                description.revision != delivery.revision
                    || description.storage_id != delivery.storage_id
            })
        {
            return;
        }
        page.body_tasks.remove(&delivery.message);
        let header = delivery.result.as_ref().ok().cloned();
        match delivery.result {
            Ok(body) => {
                page.bodies
                    .insert(delivery.message.clone(), Arc::downgrade(&body));
                page.body_leases.insert(delivery.message.clone(), body);
            }
            Err(()) => {
                page.body_errors.insert(delivery.message.clone());
            }
        }
        *page
            .body_revisions
            .entry(delivery.message.clone())
            .or_default() += 1;
        if let (HistoryViewOwner::Main(conversation), Some(body)) = (&delivery.owner, header) {
            if let Some(message) = self
                .conversation_state
                .conversations
                .iter_mut()
                .find(|item| &item.id == conversation)
                .and_then(|item| {
                    item.messages
                        .iter_mut()
                        .find(|message| message.id == delivery.message)
                })
            {
                message.metadata = body.message.metadata.clone();
                message.branches = body.message.branches.clone();
                message.summary_ref = body.message.summary_ref.clone();
                message.transcript_ref = body.message.transcript_ref.clone();
                message.model = body.message.model.clone();
            }
        }
        self.chat_ui
            .message_signature_cache
            .borrow_mut()
            .invalidate_message(&delivery.message);
    }

    pub fn cancel_history_page_loads(&mut self) {
        if self.conversation_search_state().loading {
            self.clear_conversation_search();
        }
        self.history.generation += 1;
        self.history.page_generation += 1;
        for (_, task) in self.history.archive_tasks.drain() {
            task.abort();
        }
        self.history.archives.clear();
        self.history.auxiliary_pages.clear();
        if let Some(task) = self.history.agents_load.take() {
            task.abort();
        }
        if let Some(task) = self.history.load.take() {
            task.abort();
        }
        for page in self
            .history
            .pages
            .values_mut()
            .chain(self.history.auxiliary_pages.values_mut())
        {
            page.loading = false;
            page.body_leases.clear();
            page.visible_bodies.clear();
            for (_, task) in page.body_tasks.drain() {
                task.abort();
            }
        }
    }
}

pub(super) fn preview_message(description: &MessageDescriptor) -> AiChatMessage {
    AiChatMessage {
        id: description.id.clone(),
        role: description.role,
        content: description.preview.clone(),
        timestamp_ms: description.timestamp_ms,
        model: None,
        context: None,
        thinking_content: None,
        is_streaming: false,
        metadata: None,
        tool_call_id: None,
        tool_calls: Vec::new(),
        turn: None,
        transcript_ref: None,
        summary_ref: None,
        branches: None,
        suggestions: Vec::new(),
    }
}
