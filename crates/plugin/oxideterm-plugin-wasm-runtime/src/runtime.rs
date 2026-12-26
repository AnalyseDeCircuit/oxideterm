// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! WASI/Wasmtime runtime bridge for native Wasm plugins.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use oxideterm_plugin_protocol::{
    PluginActivateRequest, PluginError, PluginEvent, PluginOutboundEffect, PluginOutboundMessage,
    PluginPermissionSet, PluginRequest, PluginRequestKind, PluginResponse, PluginRuntimeHealth,
    PluginRuntimeSupervisorState,
};
use serde::Deserialize;
use wasmtime::{
    Config as WasmConfig, Engine as WasmEngine, Instance as WasmInstance, Linker as WasmLinker,
    Memory as WasmMemory, Store as WasmStore,
};
use wasmtime_wasi::{WasiCtxBuilder, p1::WasiP1Ctx};
use zeroize::{Zeroize, Zeroizing};

use crate::execution;

// A cache owns code, never a store, host authority or guest memory. A busy
// engine cannot be shared: its epoch is the interrupt domain for one store.
#[derive(Clone, Default)]
pub struct WasmModuleCache(Arc<Mutex<Option<CachedModule>>>);

struct CachedModule {
    path: PathBuf,
    bytes: Vec<u8>,
    compiled: Arc<CompiledModule>,
}

struct CompiledModule {
    engine: WasmEngine,
    pre: wasmtime::InstancePre<GuestState>,
}

struct GuestState {
    wasi: WasiP1Ctx,
    limits: wasmtime::StoreLimits,
}

type Handler = wasmtime::TypedFunc<(i32, i32), i64>;
type Validator = fn(&[PluginOutboundMessage], &PluginPermissionSet) -> Result<(), PluginError>;

pub struct NativeWasmPluginRuntime {
    plugin_dir: PathBuf,
    entry: String,
    supervisor: PluginRuntimeSupervisorState,
    instance: Option<Arc<Mutex<NativeWasmPluginInstance>>>,
    outbound_messages: Vec<PluginOutboundMessage>,
    outbound_effects: Vec<PluginOutboundEffect>,
    validator: Option<Validator>,
    permissions: PluginPermissionSet,
    cache: Option<WasmModuleCache>,
}

struct NativeWasmPluginInstance {
    _compiled: Arc<CompiledModule>,
    store: WasmStore<GuestState>,
    instance: WasmInstance,
    memory: WasmMemory,
    alloc: Option<wasmtime::TypedFunc<i32, i32>>,
    command: Option<Handler>,
    event: Option<Handler>,
}

struct OwnedRequest(PluginRequest);

impl Drop for OwnedRequest {
    fn drop(&mut self) {
        self.0.zeroize_sensitive_host_call_args();
    }
}

#[derive(Default)]
struct PendingMessages(Vec<PluginOutboundMessage>);

impl<'de> Deserialize<'de> for PendingMessages {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Batch;
        impl<'de> serde::de::Visitor<'de> for Batch {
            type Value = PendingMessages;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a bounded Wasm message batch")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut pending = PendingMessages::default();
                while let Some(message) = seq.next_element()? {
                    pending.0.push(message);
                    if pending.0.len() > 4096 {
                        return Err(serde::de::Error::custom("Too many Wasm outbound messages"));
                    }
                }
                Ok(pending)
            }
        }
        deserializer.deserialize_seq(Batch)
    }
}

impl Drop for PendingMessages {
    fn drop(&mut self) {
        for message in &mut self.0 {
            message.zeroize_sensitive_host_call_args();
        }
    }
}

impl Drop for NativeWasmPluginInstance {
    fn drop(&mut self) {
        // Guest heaps may contain terminal selections and decoded credentials.
        self.memory.data_mut(&mut self.store).zeroize();
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum NativeWasmGuestResponse {
    Response(PluginResponse),
    Envelope {
        response: PluginResponse,
        #[serde(default)]
        messages: PendingMessages,
    },
}

struct WasmGuestCallResult {
    response: PluginResponse,
    messages: PendingMessages,
}

impl NativeWasmPluginRuntime {
    pub fn new(
        plugin_id: impl Into<String>,
        plugin_dir: impl Into<PathBuf>,
        entry: impl Into<String>,
        lifecycle_timeout: Duration,
    ) -> Self {
        Self {
            plugin_dir: plugin_dir.into(),
            entry: entry.into(),
            supervisor: PluginRuntimeSupervisorState::new(plugin_id, lifecycle_timeout),
            instance: None,
            outbound_messages: Vec::new(),
            outbound_effects: Vec::new(),
            validator: None,
            permissions: PluginPermissionSet::default(),
            cache: None,
        }
    }

    pub fn with_module_cache(mut self, cache: WasmModuleCache) -> Self {
        self.cache = Some(cache);
        self
    }

    pub fn with_outbound_validator(mut self, validate: Validator) -> Self {
        self.validator = Some(validate);
        self
    }

    pub fn drain_outbound_messages(&mut self) -> Vec<PluginOutboundMessage> {
        std::mem::take(&mut self.outbound_messages)
    }

    pub fn drain_outbound_effects(&mut self) -> Vec<PluginOutboundEffect> {
        std::mem::take(&mut self.outbound_effects)
    }

    pub async fn activate(
        &mut self,
        request: PluginActivateRequest,
    ) -> Result<PluginResponse, PluginError> {
        if self.instance.is_some() {
            self.deactivate().await?;
        }
        self.supervisor.start_activation();
        let plugin_id = request.manifest.id;
        let dir = self.plugin_dir.clone();
        let entry = self.entry.clone();
        let cache = self.cache.clone();
        let timeout = self.supervisor.lifecycle_timeout();
        let result = execution::run(move |execution| {
            let compiled = compile_plugin(&plugin_id, &dir, &entry, cache)?;
            instantiate_wasi_preview1_plugin(&plugin_id, &entry, compiled, timeout, execution)
        })
        .await;
        let result = result.and_then(|(instance, messages)| {
            self.permissions = request.permissions;
            self.capture_wasm_outbound_messages(messages)?;
            Ok(instance)
        });
        match result {
            Ok(instance) => {
                self.instance = Some(Arc::new(Mutex::new(instance)));
                self.supervisor.mark_active();
                Ok(PluginResponse::ok(
                    request.request_id,
                    serde_json::json!({
                        "state": "active", "runtime": "wasm", "wasi": "preview1",
                    }),
                ))
            }
            Err(error) => {
                self.permissions = PluginPermissionSet::default();
                self.supervisor.record_error(error.clone());
                tracing::error!(code = %error.code, "Failed to activate native Wasm plugin");
                Err(error)
            }
        }
    }

    pub async fn deactivate(&mut self) -> Result<PluginResponse, PluginError> {
        self.supervisor.start_deactivation();
        self.outbound_messages.clear();
        self.outbound_effects.clear();
        self.permissions = PluginPermissionSet::default();
        self.supervisor.kill();
        if let Some(instance) = self.instance.take() {
            execution::run(move |_| {
                drop(instance);
                Ok(())
            })
            .await?;
        }
        Ok(PluginResponse::ok(
            "wasm.deactivate",
            serde_json::json!({ "state": "inactive" }),
        ))
    }

    pub async fn call(&mut self, request: PluginRequest) -> Result<PluginResponse, PluginError> {
        let timeout = request
            .timeout_ms
            .map(Duration::from_millis)
            .unwrap_or_else(|| self.supervisor.lifecycle_timeout());
        self.execute(OwnedRequest(request), "oxideterm_plugin_command", timeout)
            .await
            .map(|(response, _)| response)
            .inspect_err(
                |error| tracing::warn!(code = %error.code, "Native Wasm plugin command failed"),
            )
    }

    pub async fn send_event(&mut self, event: PluginEvent) -> Result<PluginResponse, PluginError> {
        self.dispatch_event(event, self.supervisor.lifecycle_timeout())
            .await
            .map(|(response, _)| response)
    }

    pub async fn dispatch_event(
        &mut self,
        event: PluginEvent,
        timeout: Duration,
    ) -> Result<(PluginResponse, PluginEvent), PluginError> {
        let request = OwnedRequest(PluginRequest {
            request_id: format!("event:{}", event.name),
            kind: PluginRequestKind::SendEvent { event },
            timeout_ms: None,
        });
        let (response, mut request) = self
            .execute(request, "oxideterm_plugin_event", timeout)
            .await?;
        let PluginRequestKind::SendEvent { event } =
            std::mem::replace(&mut request.0.kind, PluginRequestKind::Health)
        else {
            unreachable!("the guest receives only serialized input");
        };
        Ok((response, event))
    }

    pub async fn kill(&mut self) -> Result<PluginResponse, PluginError> {
        self.deactivate().await
    }

    pub async fn health(&mut self) -> Result<PluginRuntimeHealth, PluginError> {
        Ok(self.supervisor.health())
    }

    async fn execute(
        &mut self,
        request: OwnedRequest,
        export_name: &'static str,
        timeout: Duration,
    ) -> Result<(PluginResponse, OwnedRequest), PluginError> {
        let instance = self.instance.clone().ok_or_else(|| {
            PluginError::runtime(
                "wasm_runtime_not_active",
                "Native WASM plugin runtime is not active",
            )
        })?;
        let (response, messages, request) = execution::run(move |execution| {
            // A cancelled terminal hook can still be unwinding on a blocking worker.
            let mut instance = instance.lock().map_err(|_| {
                PluginError::runtime("wasm_instance_failed", "Wasm instance unavailable")
            })?;
            let _deadline = execution.arm(&mut instance.store, timeout)?;
            let result = instance.call_json_request(export_name, &request.0)?;
            let messages = result.messages;
            if result.response.request_id != request.0.request_id {
                return Err(PluginError::protocol(
                    "wasm_response_request_mismatch",
                    "Native WASM plugin response request id mismatch",
                ));
            }
            Ok((result.response, messages, request))
        })
        .await?;
        self.capture_wasm_outbound_messages(messages)?;
        Ok((response, request))
    }

    fn capture_wasm_outbound_messages(
        &mut self,
        mut pending: PendingMessages,
    ) -> Result<(), PluginError> {
        // Check every rejection path before mutating registrations, health or queues.
        for message in &pending.0 {
            if message.host_call_sensitivity().is_sensitive() {
                return Err(PluginError::protocol(
                    "wasm_sensitive_host_call_unsupported",
                    "Wasm runtime cannot emit a sensitive host call",
                ));
            }
            if let PluginOutboundMessage::RegisterContribution { registration } = message {
                self.supervisor
                    .validate_registration(registration)
                    .map_err(|_| {
                        PluginError::protocol(
                            "wasm_outbound_rejected",
                            "Invalid Wasm registration owner",
                        )
                    })?;
            }
        }
        if let Some(validate) = self.validator {
            validate(&pending.0, &self.permissions)?;
        }
        for message in std::mem::take(&mut pending.0) {
            let effect = if let PluginOutboundMessage::Log { level, message } = &message {
                self.supervisor.record_log(*level, message);
                PluginOutboundEffect::None
            } else {
                self.supervisor
                    .handle_outbound_message(message.clone_public().ok_or_else(|| {
                        PluginError::protocol(
                            "wasm_outbound_rejected",
                            "Sensitive host call rejected",
                        )
                    })?)?
            };
            self.outbound_messages.push(message);
            self.outbound_effects.push(effect);
        }
        Ok(())
    }
}

impl NativeWasmPluginInstance {
    fn call_json_request(
        &mut self,
        export_name: &str,
        request: &PluginRequest,
    ) -> Result<WasmGuestCallResult, PluginError> {
        let slot = if export_name == "oxideterm_plugin_command" {
            &mut self.command
        } else {
            &mut self.event
        };
        let handler = if let Some(handler) = slot.as_ref() {
            handler.clone()
        } else {
            let handler = self
                .instance
                .get_typed_func::<(i32, i32), i64>(&mut self.store, export_name)
                .map_err(|error| {
                    PluginError::protocol(
                        "wasm_handler_missing",
                        format!("Native WASM plugin must export {export_name}: {error}"),
                    )
                })?;
            *slot = Some(handler.clone());
            handler
        };
        let request_bytes = Zeroizing::new(serde_json::to_vec(request).map_err(|error| {
            PluginError::protocol(
                "wasm_request_encode_failed",
                format!("Cannot encode native WASM plugin request: {error}"),
            )
        })?);
        let request_ptr = self.guest_alloc(request_bytes.len())?;
        self.memory
            .write(&mut self.store, request_ptr, &request_bytes)
            .map_err(|error| {
                PluginError::runtime(
                    "wasm_request_write_failed",
                    format!("Cannot write native WASM plugin request into guest memory: {error}"),
                )
            })?;
        let packed = handler
            .call(
                &mut self.store,
                (request_ptr as i32, request_bytes.len() as i32),
            )
            .map_err(|error| {
                wasm_execution_error(
                    "wasm_handler_failed",
                    export_name,
                    "execute native WASM plugin handler",
                    error,
                )
            })?;
        self.read_guest_call_result(packed)
    }

    fn drain_outbound_messages(&mut self) -> Result<PendingMessages, PluginError> {
        let Some(drain) = self
            .instance
            .get_typed_func::<(), i64>(&mut self.store, "oxideterm_plugin_drain_outbound")
            .ok()
        else {
            return Ok(PendingMessages::default());
        };
        let packed = drain.call(&mut self.store, ()).map_err(|error| {
            wasm_execution_error(
                "wasm_outbound_drain_failed",
                "oxideterm_plugin_drain_outbound",
                "drain native WASM outbound messages",
                error,
            )
        })?;
        if packed == 0 {
            return Ok(PendingMessages::default());
        }
        let bytes = self.read_guest_bytes(packed, "wasm_outbound_read_failed")?;
        serde_json::from_slice::<PendingMessages>(bytes).map_err(|error| {
            PluginError::protocol(
                "wasm_outbound_decode_failed",
                format!("Cannot decode native WASM plugin outbound messages: {error}"),
            )
        })
    }

    fn read_guest_call_result(&self, packed: i64) -> Result<WasmGuestCallResult, PluginError> {
        let response_bytes = self.read_guest_bytes(packed, "wasm_response_read_failed")?;
        let guest_response = serde_json::from_slice::<NativeWasmGuestResponse>(response_bytes)
            .map_err(|error| {
                PluginError::protocol(
                    "wasm_response_decode_failed",
                    format!("Cannot decode native WASM plugin response: {error}"),
                )
            })?;
        Ok(match guest_response {
            NativeWasmGuestResponse::Response(response) => WasmGuestCallResult {
                response,
                messages: PendingMessages::default(),
            },
            NativeWasmGuestResponse::Envelope { response, messages } => {
                WasmGuestCallResult { response, messages }
            }
        })
    }

    fn read_guest_bytes(
        &self,
        packed: i64,
        error_code: &'static str,
    ) -> Result<&[u8], PluginError> {
        const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
        let (ptr, len) = wasm_unpack_ptr_len(packed)?;
        let invalid = || PluginError::protocol(error_code, "Invalid Wasm response buffer");
        if len > MAX_RESPONSE_BYTES {
            return Err(invalid());
        }
        // The immutable store borrow prevents guest execution or growth during decoding.
        let end = ptr.checked_add(len).ok_or_else(invalid)?;
        self.memory
            .data(&self.store)
            .get(ptr..end)
            .ok_or_else(invalid)
    }

    fn guest_alloc(&mut self, len: usize) -> Result<usize, PluginError> {
        if len > i32::MAX as usize {
            return Err(PluginError::protocol(
                "wasm_request_too_large",
                "Native WASM plugin request is too large for the ABI",
            ));
        }
        let alloc = if let Some(alloc) = &self.alloc {
            alloc.clone()
        } else {
            let alloc = self
                .instance
                .get_typed_func::<i32, i32>(&mut self.store, "oxideterm_plugin_alloc")
                .map_err(|error| {
                    PluginError::protocol(
                        "wasm_alloc_missing",
                        format!("Native WASM plugin must export oxideterm_plugin_alloc: {error}"),
                    )
                })?;
            self.alloc = Some(alloc.clone());
            alloc
        };
        let ptr = alloc.call(&mut self.store, len as i32).map_err(|error| {
            wasm_execution_error(
                "wasm_alloc_failed",
                "oxideterm_plugin_alloc",
                "allocate native WASM guest memory",
                error,
            )
        })?;
        if ptr < 0 {
            return Err(PluginError::protocol(
                "wasm_alloc_invalid_pointer",
                format!("Native WASM plugin returned negative allocation pointer {ptr}"),
            ));
        }
        Ok(ptr as usize)
    }
}

fn compile_plugin(
    plugin_id: &str,
    plugin_dir: &Path,
    entry: &str,
    cache: Option<WasmModuleCache>,
) -> Result<Arc<CompiledModule>, PluginError> {
    let (path, bytes) = crate::paths::read_wasm_entry(plugin_dir, entry)?;
    if let Some(cache) = &cache {
        let cached = cache.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(item) = cached.as_ref()
            && item.path == path
            && item.bytes == bytes
            && Arc::strong_count(&item.compiled) == 1
        {
            return Ok(item.compiled.clone());
        }
    }
    let engine = wasm_runtime_engine()?;
    let module = wasmtime::Module::from_binary(&engine, &bytes).map_err(|error| {
        PluginError::runtime(
            "wasm_module_load_failed",
            format!("Cannot load native WASM plugin module \"{entry}\": {error}"),
        )
    })?;
    let mut linker: WasmLinker<GuestState> = WasmLinker::new(&engine);
    wasmtime_wasi::p1::add_to_linker_sync(&mut linker, |ctx| &mut ctx.wasi).map_err(|error| {
        PluginError::runtime(
            "wasi_link_failed",
            format!("Cannot link WASIp1 imports for native WASM plugin \"{plugin_id}\": {error}"),
        )
    })?;
    let pre = linker.instantiate_pre(&module).map_err(|error| {
        PluginError::runtime(
            "wasm_preinstantiate_failed",
            format!("Cannot pre-instantiate native WASM plugin \"{plugin_id}\": {error}"),
        )
    })?;
    let compiled = Arc::new(CompiledModule { engine, pre });
    if let Some(cache) = cache {
        *cache.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedModule {
            path,
            bytes,
            compiled: compiled.clone(),
        });
    }
    Ok(compiled)
}

fn instantiate_wasi_preview1_plugin(
    plugin_id: &str,
    entry: &str,
    compiled: Arc<CompiledModule>,
    lifecycle_timeout: Duration,
    execution: &execution::Execution,
) -> Result<(NativeWasmPluginInstance, PendingMessages), PluginError> {
    let wasi = WasiCtxBuilder::new().arg(entry).build_p1();
    let limits = wasmtime::StoreLimitsBuilder::new()
        .memory_size(256 * 1024 * 1024)
        .memories(1)
        .tables(16)
        .table_elements(262_144)
        .build();
    let mut store = WasmStore::new(&compiled.engine, GuestState { wasi, limits });
    store.limiter(|state| &mut state.limits);
    store.epoch_deadline_trap();
    let _deadline = execution.arm(&mut store, lifecycle_timeout)?;
    let instance = compiled.pre.instantiate(&mut store).map_err(|error| {
        wasm_execution_error(
            "wasm_instantiate_failed",
            plugin_id,
            "instantiate native WASM plugin",
            error,
        )
    })?;
    let memory = instance.get_memory(&mut store, "memory").ok_or_else(|| {
        PluginError::protocol(
            "wasm_memory_missing",
            format!("Native WASM plugin \"{plugin_id}\" must export memory"),
        )
    })?;
    let mut guest = NativeWasmPluginInstance {
        _compiled: compiled.clone(),
        store,
        instance,
        memory,
        alloc: None,
        command: None,
        event: None,
    };
    let start = guest
        .instance
        .get_typed_func::<(), ()>(&mut guest.store, "_start")
        .map_err(|error| {
            PluginError::protocol(
                "wasm_start_missing",
                format!("Native WASM plugin \"{plugin_id}\" must export WASIp1 _start: {error}"),
            )
        })?;
    start.call(&mut guest.store, ()).map_err(|error| {
        wasm_execution_error(
            "wasm_start_failed",
            plugin_id,
            "execute native WASM plugin _start",
            error,
        )
    })?;
    let messages = guest.drain_outbound_messages()?;
    Ok((guest, messages))
}

fn wasm_runtime_engine() -> Result<WasmEngine, PluginError> {
    let mut config = WasmConfig::new();
    // Wasm plugins run inside Wasmtime, not a process that can be killed by the
    // OS. Epoch interruption ties lifecycle timeout to the engine so a tight
    // guest loop traps instead of occupying a runtime worker forever.
    config.epoch_interruption(true);
    WasmEngine::new(&config).map_err(|error| {
        PluginError::runtime(
            "wasm_engine_unavailable",
            format!("Cannot create native WASM runtime engine: {error}"),
        )
    })
}

fn wasm_unpack_ptr_len(packed: i64) -> Result<(usize, usize), PluginError> {
    if packed < 0 {
        return Err(PluginError::protocol(
            "wasm_response_invalid_pointer",
            format!("Native WASM plugin returned negative response pointer {packed}"),
        ));
    }
    // The selected ABI packs `(ptr, len)` as `ptr << 32 | len`. Keeping the
    // layout explicit lets non-Rust Wasm plugins implement the same boundary
    // without depending on native Rust structs.
    let packed = packed as u64;
    let ptr = (packed >> 32) as usize;
    let len = (packed & 0xffff_ffff) as usize;
    if len == 0 {
        return Err(PluginError::protocol(
            "wasm_response_empty",
            "Native WASM plugin returned an empty response buffer",
        ));
    }
    Ok((ptr, len))
}

pub(crate) fn wasm_execution_error(
    code: &'static str,
    plugin_id: &str,
    action: &str,
    error: wasmtime::Error,
) -> PluginError {
    if let Some(exit) = error.downcast_ref::<wasmtime_wasi::I32Exit>() {
        if exit.0 == 0 {
            return PluginError::runtime(
                code,
                format!("Native WASM plugin \"{plugin_id}\" exited while trying to {action}"),
            );
        }
        return PluginError::runtime(
            "wasm_exit_status",
            format!(
                "Native WASM plugin \"{plugin_id}\" exited with status {} while trying to {action}",
                exit.0
            ),
        );
    }
    PluginError::runtime(
        code,
        format!("Cannot {action} for \"{plugin_id}\": {error}"),
    )
}
