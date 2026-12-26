use std::{
    collections::HashMap,
    sync::{Arc, RwLock, Weak},
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot};

use crate::{AcpHostToolCall, AcpHostToolDefinition, AcpHostToolResponse};

pub(crate) const MCP_PROTOCOL_VERSION: &str = "2025-06-18";
pub(crate) const MCP_REQUEST_BODY_LIMIT: usize = 1024 * 1024;

pub(crate) struct AcpHostToolsProtocol {
    catalog: RwLock<AcpHostToolCatalog>,
    call_tx: mpsc::Sender<AcpHostToolCall>,
    authorization_digest: [u8; 32],
}

struct AcpHostToolCatalog {
    turn: Arc<()>,
    definitions: Vec<AcpHostToolDefinition>,
    execution_names: HashMap<String, String>,
}

impl AcpHostToolCatalog {
    fn new(definitions: Vec<AcpHostToolDefinition>) -> Self {
        let execution_names = definitions
            .iter()
            .map(|definition| (definition.name.clone(), definition.execution_name.clone()))
            .collect();
        Self {
            turn: Arc::new(()),
            definitions,
            execution_names,
        }
    }
}

impl AcpHostToolsProtocol {
    pub(crate) fn new(
        definitions: Vec<AcpHostToolDefinition>,
        call_tx: mpsc::Sender<AcpHostToolCall>,
        authorization_header: &str,
    ) -> Self {
        Self {
            catalog: RwLock::new(AcpHostToolCatalog::new(definitions)),
            call_tx,
            authorization_digest: authorization_digest(authorization_header.as_bytes()),
        }
    }

    pub(crate) fn replace_definitions(&self, definitions: Vec<AcpHostToolDefinition>) {
        // The provider reconnects to this conversation-scoped server for each
        // turn, so the next tools/list observes current policy and MCP state.
        *self.catalog.write().expect("ACP tool catalog write lock") =
            AcpHostToolCatalog::new(definitions);
    }

    pub(crate) fn authorized(&self, authorization_header: Option<&[u8]>) -> bool {
        let Some(authorization_header) = authorization_header else {
            return false;
        };
        authorization_digest(authorization_header)
            .ct_eq(&self.authorization_digest)
            .into()
    }

    pub(crate) fn turn(&self) -> Weak<()> {
        Arc::downgrade(
            &self
                .catalog
                .read()
                .expect("ACP tool catalog read lock")
                .turn,
        )
    }

    pub(crate) async fn handle_message(&self, request: Value, turn: Weak<()>) -> ProtocolResponse {
        let Some(object) = request.as_object() else {
            return ProtocolResponse::json(json_rpc_error(
                Value::Null,
                -32600,
                "Invalid JSON-RPC request.",
            ));
        };
        let id = object.get("id").cloned();
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return ProtocolResponse::json(json_rpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "JSON-RPC method is required.",
            ));
        };
        if id.is_none() {
            // Stateless MCP notifications do not require a response body.
            return ProtocolResponse::accepted();
        }
        let id = id.unwrap_or(Value::Null);
        match method {
            "initialize" => ProtocolResponse::json(json_rpc_result(
                id,
                json!({
                    "protocolVersion": request
                        .pointer("/params/protocolVersion")
                        .and_then(Value::as_str)
                        .unwrap_or(MCP_PROTOCOL_VERSION),
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "OxideTerm Application Tools",
                        "version": oxideterm_environment::app_version(),
                    },
                }),
            )),
            "ping" => ProtocolResponse::json(json_rpc_result(id, json!({}))),
            "tools/list" => {
                let catalog = self.catalog.read().expect("ACP tool catalog read lock");
                let tools = catalog
                    .definitions
                    .iter()
                    .map(|definition| {
                        json!({
                            "name": definition.name,
                            "description": definition.description,
                            "inputSchema": definition.input_schema,
                        })
                    })
                    .collect::<Vec<_>>();
                ProtocolResponse::json(json_rpc_result(id, json!({ "tools": tools })))
            }
            "tools/call" => self.handle_tool_call(id, &request, turn).await,
            _ => ProtocolResponse::json(json_rpc_error(id, -32601, "MCP method not found.")),
        }
    }

    async fn handle_tool_call(
        &self,
        id: Value,
        request: &Value,
        turn: Weak<()>,
    ) -> ProtocolResponse {
        let Some(name) = request.pointer("/params/name").and_then(Value::as_str) else {
            return ProtocolResponse::json(json_rpc_error(id, -32602, "Tool name is required."));
        };
        let execution_name = {
            let catalog = self.catalog.read().expect("ACP tool catalog read lock");
            if turn.strong_count() == 0 {
                return ProtocolResponse::json(json_rpc_error(
                    id,
                    -32603,
                    "The OxideTerm ACP tool turn is no longer active.",
                ));
            }
            catalog.execution_names.get(name).cloned()
        };
        let Some(execution_name) = execution_name else {
            return ProtocolResponse::json(json_rpc_error(
                id,
                -32602,
                "Tool is not exposed by OxideTerm.",
            ));
        };
        let arguments = request
            .pointer("/params/arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !arguments.is_object() {
            return ProtocolResponse::json(json_rpc_error(
                id,
                -32602,
                "Tool arguments must be an object.",
            ));
        }
        let (response_tx, response_rx) = oneshot::channel();
        let call = AcpHostToolCall::new(
            uuid::Uuid::new_v4().to_string(),
            execution_name,
            arguments,
            turn,
            response_tx,
        );
        if let Err(error) = self.call_tx.try_send(call) {
            let message = match error {
                mpsc::error::TrySendError::Full(_) => "OxideTerm tool executor is busy.",
                mpsc::error::TrySendError::Closed(_) => "OxideTerm tool executor is unavailable.",
            };
            return ProtocolResponse::json(json_rpc_error(id, -32603, message));
        }
        let response = response_rx.await.unwrap_or_else(|_| {
            AcpHostToolResponse::error("OxideTerm tool execution was cancelled.")
        });
        let mut content = vec![json!({"type":"text","text":response.content})];
        content.extend(response.images.into_iter().map(|image| {
            json!({
                "type":"image","mimeType":image.mime_type,"data":image.data
            })
        }));
        ProtocolResponse::json(json_rpc_result(
            id,
            json!({
                "content": content,
                "isError": response.is_error,
            }),
        ))
    }
}

fn authorization_digest(value: &[u8]) -> [u8; 32] {
    Sha256::digest(value).into()
}

fn json_rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn json_rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

pub(crate) struct ProtocolResponse {
    pub status: http::StatusCode,
    pub body: Option<Value>,
}

impl ProtocolResponse {
    fn json(body: Value) -> Self {
        Self {
            status: http::StatusCode::OK,
            body: Some(body),
        }
    }

    fn accepted() -> Self {
        Self {
            status: http::StatusCode::ACCEPTED,
            body: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AcpHostToolDefinition;

    #[tokio::test]
    async fn replacing_identical_tools_invalidates_queued_and_slow_requests() {
        let (tx, mut rx) = mpsc::channel(2);
        let tools = vec![AcpHostToolDefinition::new("inspect", "Inspect", json!({}))];
        let protocol = AcpHostToolsProtocol::new(tools.clone(), tx, "Bearer test");
        let request = json!({"id": 1, "method": "tools/call", "params": {"name": "inspect"}});
        let slow = protocol.turn();
        let pending = protocol.handle_message(request.clone(), protocol.turn());
        tokio::pin!(pending);
        tokio::select! {
            biased;
            _ = &mut pending => panic!("queued call must wait for a response"),
            _ = std::future::ready(()) => {}
        }
        let call = rx.try_recv().unwrap();
        assert!(call.is_current());
        protocol.replace_definitions(tools);
        assert!(!call.is_current());
        let stale = protocol.handle_message(request, slow).await;
        assert_eq!(stale.body.unwrap()["error"]["code"], -32603);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn full_executor_queue_rejects_additional_tool_calls() {
        let (call_tx, _call_rx) = mpsc::channel(1);
        let (response_tx, _response_rx) = oneshot::channel();
        call_tx
            .try_send(AcpHostToolCall::new(
                "pending-call".to_string(),
                "inspect_host_tools".to_string(),
                json!({}),
                Weak::new(),
                response_tx,
            ))
            .unwrap();
        let protocol = AcpHostToolsProtocol::new(
            vec![AcpHostToolDefinition::new(
                "inspect_host_tools",
                "Inspect Host Tools.",
                json!({ "type": "object" }),
            )],
            call_tx,
            "Bearer test",
        );

        let response = protocol
            .handle_message(
                json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/call",
                    "params": {
                        "name": "inspect_host_tools",
                        "arguments": {},
                    },
                }),
                protocol.turn(),
            )
            .await;

        assert_eq!(
            response
                .body
                .as_ref()
                .and_then(|body| body.pointer("/error/message").and_then(Value::as_str)),
            Some("OxideTerm tool executor is busy.")
        );
    }
}
