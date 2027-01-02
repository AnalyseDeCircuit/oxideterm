#[cfg(not(target_family = "wasm"))]
mod acp;
#[path = "acp/model.rs"]
mod acp_model;
#[path = "acp/cursor.rs"]
mod cursor;
#[path = "acp/handoff.rs"]
mod handoff;
pub use acp_model::*;
#[cfg(not(target_family = "wasm"))]
pub use cursor::CursorResponseSender;
pub use cursor::{CursorAskQuestion, CursorCreatePlan, CursorRequest};
pub use handoff::{
    AcpConversationHandoffCursor, AiMessageBackendKind, AiMessageBackendProvenance,
    acp_conversation_handoff_cursor, ai_message_backend_provenance, build_acp_conversation_handoff,
    store_ai_message_backend_provenance,
};
pub mod agent;
mod application_tools;
mod auto_policy;
mod chat;
pub mod chat_tools;
mod context_sanitizer;
mod context_window;
mod context_window_catalog;
mod conversation_workbench;
pub use conversation_workbench::{
    AiConversationSessionScope, ConversationSearchHit, ConversationSearchQuery,
    ai_conversation_session_scope, format_conversation_markdown, search_in_memory_conversations,
    store_ai_conversation_session_scope,
};
mod images;
#[cfg(not(target_family = "wasm"))]
mod key_store;
#[cfg(not(target_family = "wasm"))]
pub use images::prepare_image_attachment;
pub use images::{
    AI_IMAGE_MAX_ATTACHMENTS, AI_IMAGE_MAX_BYTES, AI_IMAGE_MAX_PIXELS, AI_IMAGE_REQUEST_BYTES,
    AiImageAttachment, AiImageInput, AiImageTokenEstimate, estimate_image_tokens, message_images,
    model_image_input, prepare_image_history, set_message_images,
};
mod history_journal;
pub use history_journal::{
    HistoryMutation, HistoryStreamDelta, HistoryStreamSnapshot, HistoryTextUpdate,
};
#[path = "persistence/view.rs"]
mod history_view;
#[path = "persistence/live_windows.rs"]
mod live_windows;
mod mcp;
mod orchestrator;
#[cfg(not(target_family = "wasm"))]
mod persistence;
mod policy;
mod profiles;
mod provider_embeddings;
pub mod provider_headers;
pub use provider_headers::SharedAiProviderHeaders;
pub mod provider_proxy;
mod providers;
#[cfg(not(target_family = "wasm"))]
mod rag;
#[path = "rag/chunker.rs"]
mod rag_chunker;
#[path = "rag/keyword.rs"]
pub mod rag_keyword;
#[path = "rag/model.rs"]
mod rag_model;
mod reasoning;
mod references;
mod responses_state;
mod runtime_context;
mod settings;
mod slash;
#[cfg(not(target_family = "wasm"))]
mod smart_import;
pub mod stream_state;
#[cfg(not(target_family = "wasm"))]
mod streaming;
mod suggestions;
mod target_projection;
pub mod terminal_observation;
#[cfg(not(target_family = "wasm"))]
pub mod tool_loop;
mod tool_protocol;
pub mod tool_resources;
pub mod tool_result_protocol;
mod types;
pub mod web;
#[cfg(not(target_family = "wasm"))]
pub use smart_import::*;

#[cfg(not(target_family = "wasm"))]
pub use acp::{
    AcpAgentRuntime, AcpClientEvent, AcpClientEventSender, AcpConnectionError,
    AcpConnectionManager, AcpLaunchConfig, AcpLaunchConfigError, AcpManagedEvent,
    AcpManagedPromptRequest, AcpStdioLauncher, acp_auth_methods,
    acp_client_event_to_ai_stream_events, acp_internal_error, acp_kill_terminal_request_id,
    acp_kill_terminal_response, acp_launch_command_available, acp_method_not_found,
    acp_permission_cancelled_response, acp_permission_request_projection,
    acp_permission_response_for_decision, acp_permission_response_for_option,
    acp_release_terminal_request_id, acp_release_terminal_response, acp_session_config_options,
    acp_session_mode_state, acp_session_notification_to_ai_stream_events, acp_session_state_update,
    acp_terminal_create_spec, acp_terminal_created_response, acp_terminal_not_found_error,
    acp_terminal_output_request_id, acp_terminal_output_response, acp_wait_terminal_request_id,
    acp_wait_terminal_response, build_acp_initialize_request, build_acp_stdio_launcher,
    discover_acp_session_config_options, initialize_acp_agent, next_acp_file_review_id,
    next_acp_terminal_id, resolve_acp_read_text_file_request,
    resolve_acp_terminal_working_directory, resolve_acp_write_text_file_request,
    resolve_acp_write_text_file_target, with_acp_agent_runtime, with_acp_agent_runtime_events,
    write_acp_validated_text_file,
};
pub use chat::{
    agent_chat_message, ai_conversation_turn_count, apply_chat_request_overrides,
    generate_chat_title,
};
pub use context_sanitizer::{
    preference_is_safe_to_persist, sanitize_api_messages_for_provider,
    sanitize_chat_state_for_persistence, sanitize_for_ai, sanitize_for_persistence,
    sanitize_json_for_ai, sanitize_json_for_persistence, sanitize_json_text_for_ai,
    sanitize_json_text_for_persistence, sanitize_tool_arguments_json_for_persistence,
    sanitize_tool_arguments_text_for_persistence, sanitize_tool_protocol_json_for_persistence,
    sanitize_tool_result_json_for_persistence,
};
pub use context_window::{
    ContextWindowSource, DEFAULT_CONTEXT_WINDOW, ModelContextWindowInfo,
    extract_context_window_from_model_name, learned_context_window, model_context_window,
    model_context_window_info, parse_context_window_from_error, record_learned_context_window,
};
pub use context_window_catalog::{ModelsDevCatalog, parse_models_dev_catalog};
#[cfg(not(target_family = "wasm"))]
pub use context_window_catalog::{
    models_dev_catalog_sync_allowed, refresh_models_dev_catalog_if_stale,
    set_models_dev_catalog_sync_policy,
};
pub use history_view::{
    AgentCommunicationPage, ConversationHead, HISTORY_CACHE_BYTES, HISTORY_PAGE_SIZE,
    HistoryContentCursor, HistoryContentPage, HistoryCursor, HistoryEventLocation,
    HistoryMessageView, HistoryPage, MessageDescriptor, MessagePage, PersistedDiagnosticEvent,
    PersistedTranscriptEntry, agent_history_branch,
};
#[cfg(not(target_family = "wasm"))]
pub use key_store::AiProviderKeyStore;
pub use live_windows::{live_content_page, live_message_view};
#[cfg(not(target_family = "wasm"))]
pub use mcp::McpRegistry;
pub use mcp::{
    DEFAULT_MCP_REQUEST_TIMEOUT_SECS, MAX_MCP_REQUEST_TIMEOUT_SECS, MIN_MCP_REQUEST_TIMEOUT_SECS,
    McpAuthHeaderMode, McpCallToolResult, McpResource, McpResourceContent, McpServerConfig,
    McpServerStateSnapshot, McpTransport, is_mcp_tool_name, mcp_resource_output, mcp_tool_output,
};
pub use orchestrator::{
    OrchestratorArgumentError, canonicalize_orchestrator_tool_arguments,
    orchestrator_tool_definitions,
};
#[cfg(not(target_family = "wasm"))]
pub use persistence::{
    AiChatPersistenceStore, ConversationStore, HISTORY_PENDING_BYTES, HistoryWriteState,
    HistoryWriter,
};
pub use policy::{
    AiActionRisk, AiPolicyDecision, AiPolicyDecisionKind, AiPolicySafetyMode, AiToolUsePolicy,
    denied_commands, has_denied_commands, is_command_denied, is_orchestrator_tool_name,
    orchestrator_approval_key_for_tool, orchestrator_risk_for_tool, resolve_ai_policy_decision,
};
pub use profiles::{AiExecutionBackend, resolve_ai_reasoning_effort, tool_policy_from_parts};
pub use provider_embeddings::{
    AiChatEmbeddingApiKeyDecision, AiEmbeddingMode, AiEmbeddingProviderReason,
    ResolvedAiEmbeddingProvider, ai_embedding_requires_api_key, ai_provider_supports_embeddings,
    resolve_ai_embedding_provider, resolve_chat_embedding_api_key,
};
#[cfg(not(target_family = "wasm"))]
pub use provider_embeddings::{embed_query_text, embed_texts};
pub use providers::{
    AI_PROVIDER_TEMPLATES, active_model_selection, active_provider_view, generated_provider_id,
    is_local_provider_url, model_selector_display_name, model_selector_truncated_label,
    model_selector_visible_provider_groups, new_provider_from_template, provider_id,
    provider_string, provider_template_by_type, provider_view, provider_views,
    resolve_model_selector_provider_probe, update_provider,
};
#[cfg(not(target_family = "wasm"))]
pub use providers::{
    check_model_selector_provider_online, check_openai_compatible_model_selector_provider_online,
    fetch_provider_models,
};
#[cfg(not(target_family = "wasm"))]
pub use rag::store::HnswIndexStatus;
#[cfg(not(target_family = "wasm"))]
pub use rag::{
    RagError, RagStore, rag_add_document, rag_copy_document, rag_create_blank_document,
    rag_create_collection, rag_delete_collection, rag_document_semantic_index_state,
    rag_get_collection_stats, rag_get_document, rag_get_document_content,
    rag_get_pending_embeddings, rag_keyword_index_state, rag_list_collections, rag_list_documents,
    rag_reindex_collection, rag_reindex_collection_with_progress, rag_remove_document,
    rag_save_document, rag_save_document_text, rag_search, rag_store_embeddings,
    rag_update_document,
};
pub use rag_model::{
    AddDocumentRequest as RagAddDocumentRequest, CollectionResponse as RagCollectionResponse,
    CreateBlankDocumentRequest as RagCreateBlankDocumentRequest,
    CreateCollectionRequest as RagCreateCollectionRequest, DocChunk as RagDocChunk, DocScope,
    DocScopeRequest as RagDocScopeRequest, DocumentContentResponse as RagDocumentContentResponse,
    DocumentResponse as RagDocumentResponse, DocumentSaveOutcome as RagDocumentSaveOutcome,
    EmbeddingInputRequest as RagEmbeddingInputRequest, KeywordIndexState as RagKeywordIndexState,
    PaginatedDocuments as RagPaginatedDocuments,
    PendingEmbeddingResponse as RagPendingEmbeddingResponse, SearchRequest as RagSearchRequest,
    SearchResultResponse as RagSearchResultResponse, SemanticIndexState as RagSemanticIndexState,
    StatsResponse as RagStatsResponse, StoreEmbeddingsRequest as RagStoreEmbeddingsRequest,
};
pub use reasoning::{
    AiModelReasoningCapability, AiReasoningLevel, AiReasoningRequestFormat,
    model_reasoning_capability, normalize_reasoning_level_for_model,
};
pub use references::{
    ai_reference_context_block, ai_reference_label, current_terminal_context_system_message,
    extract_ai_error_context, infer_ai_cwd,
};
pub use responses_state::{
    append_responses_round, has_responses_history, responses_round_state, scope_responses_history,
};
#[cfg(not(target_family = "wasm"))]
pub use runtime_context::{
    AiRunCommandOwner, AiRuntimeAuthority, AiSftpRuntimeOwner, RuntimeCapabilityRegistry,
    RuntimeOwnerRegistration, ValidatedRuntimeHandle,
};
pub use runtime_context::{
    RUNTIME_CONTEXT_MESSAGE_ID, RuntimeCapability, RuntimeContextError, RuntimeContextSnapshot,
    RuntimeHandleId, RuntimeHandleProjection, RuntimeOwnerGeneration, RuntimeOwnerKey,
    RuntimeOwnerKind, RuntimeRegistryEpoch, RuntimeRevocationReason, RuntimeValidationError,
    RuntimeValidationFailure, StableResourceKind, StableResourceRef, ToolSessionId,
};
pub use settings::{
    AiProviderKeyDisplayState, AiProviderRefreshKeyPolicy, add_provider_from_template,
    add_provider_model, apply_provider_model_refresh, provider_chat_requires_key,
    provider_key_display_state, provider_refresh_key_policy, remove_provider_at,
    remove_provider_at_with_scoped_settings, select_provider_model, set_active_provider_selection,
    take_provider_key_secret,
};
pub use slash::{
    AI_PARTICIPANTS, AI_REFERENCES, AI_SLASH_COMMANDS, AiAutocompleteCandidate, AiAutocompleteKind,
    AiDetectedIntent, AiInputTokenAtCursor, AiInputTokenType, AiParsedInput, AiParticipantDef,
    AiParticipantMatch, AiReferenceDef, AiReferenceMatch, AiSlashCommand,
    ai_autocomplete_candidates, ai_detected_intent_system_prompt, ai_help_markdown,
    ai_input_system_prompt, ai_input_token_at_cursor, apply_ai_autocomplete_candidate,
    detect_ai_intent, parse_ai_user_input, resolve_ai_participant, resolve_ai_reference,
    resolve_ai_slash_command, slash_task_system_prompt,
};
pub use stream_state::*;
#[cfg(not(target_family = "wasm"))]
pub use streaming::{stream_chat_completion, stream_chat_completion_with};
pub use suggestions::{
    AiSuggestionParseResult, ai_has_partial_suggestions_block, ai_visible_suggestion_content,
    parse_ai_suggestions,
};
pub use target_projection::{
    AiIdeTargetInput, AiSftpTargetInput, AiTargetProjection, connect_result_terminal_projection,
    ide_workspace_target_projection, opened_local_terminal_projection, sftp_target_projection,
};
pub use tool_protocol::{ai_should_trigger_hard_deny, ai_user_explicitly_requested_json};
pub use tool_result_protocol::{
    AI_TOOL_MODEL_ERROR_MESSAGE_MAX_CHARS, AI_TOOL_MODEL_ERROR_OUTPUT_MAX_CHARS,
    AI_TOOL_MODEL_OUTPUT_MAX_CHARS, AI_TOOL_MODEL_SUMMARY_MAX_CHARS, AiExecutedToolResult,
    ai_insert_execution_shortcuts_for_model, ai_insert_non_empty_model_array,
    ai_to_usable_budget_threshold, ai_tool_result_envelope_or_legacy,
    ai_tool_result_evidence_facts_for_model, ai_tool_result_model_content,
    ai_tool_result_model_error, truncate_ai_tool_result_for_model,
};
pub use types::{
    AiApiProtocol, AiChatMessage, AiChatMessageMetadata, AiChatRole, AiChatState,
    AiChatStreamConfig, AiCompactionPolicy, AiConversation, AiFollowUpSuggestion, AiHistoryRange,
    AiMessageBranches, AiProviderTemplate, AiProviderView, AiStreamEvent, AiToolCall, AiToolChoice,
    AiToolDefinition, ModelSelectorProviderGroup, ModelSelectorProviderProbe, ProviderModelRefresh,
    SharedAiProviderKey, stream_error_http_status, stream_error_label,
};

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
