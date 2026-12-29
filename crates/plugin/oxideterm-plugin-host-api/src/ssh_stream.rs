// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Process-owned direct-tcpip channels. Only opaque stream IDs cross stdio.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use oxideterm_plugin_protocol::{PluginError, PluginHostCall, PluginPermissionSet, PluginResponse};
use oxideterm_ssh::{
    BoxedSshForwardStream, ConnectionConsumer, ConnectionConsumerLease, NodeId, NodeRouter,
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf, split},
    sync::Mutex as AsyncMutex,
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::capabilities::NATIVE_PLUGIN_CAPABILITY_NETWORK_SSH_STREAM;

pub(crate) const MAX_STREAMS_PER_PLUGIN: usize = 16;
const MAX_STREAM_CHUNK_BYTES: usize = 256 * 1024;
const DEFAULT_READ_MAX_BYTES: usize = 64 * 1024;
const DEFAULT_READ_TIMEOUT_MS: u64 = 5_000;
const MAX_READ_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_CONNECT_TIMEOUT_MS: u64 = 10_000;
const MAX_CONNECT_TIMEOUT_MS: u64 = 30_000;
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const CLOSE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) fn stream_wait_budget() -> Duration {
    Duration::from_millis(MAX_CONNECT_TIMEOUT_MS.max(MAX_READ_TIMEOUT_MS))
}

#[derive(Clone, Default)]
pub struct SshStreamRegistry {
    streams: Arc<Mutex<HashMap<String, Stream>>>,
    stopped: CancellationToken,
}

struct Stream {
    owner_plugin_id: String,
    cancelled: CancellationToken,
    // A pending open already occupies a slot. Only the registry owns the lease;
    // outstanding I/O can retain a half but cannot prolong node ownership.
    channel: Option<Channel>,
}

struct Channel {
    reader: Arc<AsyncMutex<ReadHalf<BoxedSshForwardStream>>>,
    writer: Arc<AsyncMutex<WriteHalf<BoxedSshForwardStream>>>,
    _lease: ConnectionConsumerLease,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.cancelled.cancel();
    }
}

impl SshStreamRegistry {
    fn reserve(&self, plugin_id: &str) -> Result<(String, CancellationToken), PluginError> {
        let mut streams = self.streams.lock().expect("SSH stream registry");
        if self.stopped.is_cancelled() {
            return Err(not_found());
        }
        let owned = streams.values().filter(|s| s.owner_plugin_id == plugin_id);
        if owned.count() >= MAX_STREAMS_PER_PLUGIN {
            return Err(PluginError::runtime(
                "ssh_stream_limit",
                "Plugin SSH stream limit reached",
            ));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let cancelled = CancellationToken::new();
        streams.insert(
            id.clone(),
            Stream {
                owner_plugin_id: plugin_id.to_owned(),
                cancelled: cancelled.clone(),
                channel: None,
            },
        );
        Ok((id, cancelled))
    }

    fn attach(
        &self,
        id: &str,
        lease: ConnectionConsumerLease,
        stream: BoxedSshForwardStream,
    ) -> Result<(), PluginError> {
        let (reader, writer) = split(stream);
        let mut streams = self.streams.lock().expect("SSH stream registry");
        // Cleanup may have won the race with the SSH server's confirmation.
        let slot = streams.get_mut(id).ok_or_else(not_found)?;
        slot.channel = Some(Channel {
            reader: Arc::new(AsyncMutex::new(reader)),
            writer: Arc::new(AsyncMutex::new(writer)),
            _lease: lease,
        });
        Ok(())
    }

    async fn open(
        &self,
        plugin_id: &str,
        router: &NodeRouter,
        args: &Value,
    ) -> Result<Value, PluginError> {
        let node = NodeId::new(required_string(args, "nodeId")?);
        let host = required_string(args, "host")?;
        let port = args["port"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n != 0)
            .ok_or_else(|| invalid("port must be an integer from 1 to 65535"))?;
        let wait = timeout_arg(args, DEFAULT_CONNECT_TIMEOUT_MS, MAX_CONNECT_TIMEOUT_MS)?;
        let (id, cancelled) = self.reserve(plugin_id)?;
        let connect = async {
            let consumer = ConnectionConsumer::PortForward(format!("sshStream:{id}"));
            let lease = router
                .lease_connection_wait(&node, consumer, wait)
                .await
                .map_err(|_| {
                    PluginError::runtime("ssh_stream_node_unavailable", "SSH node unavailable")
                })?;
            let stream = lease
                .handle()
                .open_direct_tcpip(host, port, "127.0.0.1", 0)
                .await
                .map_err(|_| {
                    PluginError::runtime("ssh_stream_open_failed", "Cannot open SSH stream")
                })?;
            self.attach(&id, lease, stream)
        };
        let result = tokio::select! {
            biased;
            _ = cancelled.cancelled() => Err(not_found()),
            result = timeout(wait, connect) => result.unwrap_or_else(|_| Err(
                PluginError::runtime("ssh_stream_connect_timeout", "SSH stream connection timed out")
            )),
        };
        if let Err(error) = result {
            self.streams
                .lock()
                .expect("SSH stream registry")
                .remove(&id);
            return Err(error);
        }
        Ok(json!({ "streamId": id }))
    }

    fn half<T>(
        &self,
        plugin_id: &str,
        id: &str,
        select: impl FnOnce(&Channel) -> Arc<AsyncMutex<T>>,
    ) -> Result<(Arc<AsyncMutex<T>>, CancellationToken), PluginError> {
        let streams = self.streams.lock().expect("SSH stream registry");
        let stream = streams
            .get(id)
            .filter(|s| s.owner_plugin_id == plugin_id)
            .ok_or_else(not_found)?;
        let channel = stream.channel.as_ref().ok_or_else(not_found)?;
        Ok((select(channel), stream.cancelled.clone()))
    }

    async fn read(&self, plugin_id: &str, args: &Value) -> Result<Value, PluginError> {
        let id = required_string(args, "streamId")?;
        let (reader, cancelled) = self.half(plugin_id, id, |c| c.reader.clone())?;
        let max_bytes = match args.get("maxBytes") {
            None => DEFAULT_READ_MAX_BYTES,
            Some(n) => n
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| (1..=MAX_STREAM_CHUNK_BYTES).contains(n))
                .ok_or_else(|| {
                    invalid(&format!(
                        "maxBytes must be between 1 and {MAX_STREAM_CHUNK_BYTES}"
                    ))
                })?,
        };
        let wait = timeout_arg(args, DEFAULT_READ_TIMEOUT_MS, MAX_READ_TIMEOUT_MS)?;
        let mut bytes = Zeroizing::new(vec![0; max_bytes]);
        let read = async { reader.lock().await.read(&mut bytes).await };
        let count = tokio::select! {
            biased;
            _ = cancelled.cancelled() => return Err(not_found()),
            result = timeout(wait, read) => match result {
                Ok(Ok(n)) => Some(n),
                Ok(Err(_)) => return Err(PluginError::runtime("ssh_stream_read_failed", "SSH stream read failed")),
                Err(_) => None,
            }
        };
        Ok(json!({
            "streamId": id,
            "dataBase64": STANDARD.encode(&bytes[..count.unwrap_or_default()]),
            "eof": count == Some(0),
            "timedOut": count.is_none(),
        }))
    }

    async fn write(&self, plugin_id: &str, args: &Value) -> Result<Value, PluginError> {
        let id = required_string(args, "streamId")?;
        let (writer, cancelled) = self.half(plugin_id, id, |c| c.writer.clone())?;
        let data = args["dataBase64"]
            .as_str()
            .ok_or_else(|| invalid("dataBase64 must be a string"))?;
        // Bound allocation before decoding; padding can hide up to two excess bytes.
        if data.len() > MAX_STREAM_CHUNK_BYTES.div_ceil(3) * 4 {
            return Err(invalid("SSH stream chunk too large"));
        }
        let bytes = Zeroizing::new(
            STANDARD
                .decode(data)
                .map_err(|_| invalid("Invalid base64 data"))?,
        );
        if bytes.len() > MAX_STREAM_CHUNK_BYTES {
            return Err(invalid("SSH stream chunk too large"));
        }
        let write = async {
            let mut writer = writer.lock().await;
            writer.write_all(&bytes).await?;
            writer.flush().await
        };
        tokio::select! {
            biased;
            _ = cancelled.cancelled() => return Err(not_found()),
            result = timeout(WRITE_TIMEOUT, write) => {
                if !matches!(result, Ok(Ok(()))) {
                    // A partial write cannot safely be retried on the same byte stream.
                    self.streams.lock().expect("SSH stream registry").remove(id);
                    return Err(PluginError::runtime("ssh_stream_write_failed", "SSH stream write failed"));
                }
            }
        }
        Ok(json!({ "streamId": id, "bytesWritten": bytes.len() }))
    }

    async fn close(&self, plugin_id: &str, args: &Value) -> Result<Value, PluginError> {
        let id = required_string(args, "streamId")?;
        let writer = {
            let mut streams = self.streams.lock().expect("SSH stream registry");
            let stream = streams
                .get(id)
                .filter(|s| s.owner_plugin_id == plugin_id)
                .ok_or_else(not_found)?;
            let writer = stream
                .channel
                .as_ref()
                .ok_or_else(not_found)?
                .writer
                .clone();
            streams.remove(id);
            writer
        };
        // Release the lease and interrupt pending I/O before awaiting remote backpressure.
        let closed = matches!(
            timeout(CLOSE_SHUTDOWN_TIMEOUT, async {
                writer.lock().await.shutdown().await
            })
            .await,
            Ok(Ok(()))
        );
        Ok(json!({ "streamId": id, "closed": closed }))
    }

    pub fn close_plugin_streams(&self, plugin_id: &str) -> usize {
        let mut streams = self.streams.lock().expect("SSH stream registry");
        let before = streams.len();
        streams.retain(|_, s| s.owner_plugin_id != plugin_id);
        before - streams.len()
    }

    pub(crate) fn shutdown(&self, plugin_id: &str) {
        // A queued blocking resolver must not reopen channels after process exit.
        self.stopped.cancel();
        self.close_plugin_streams(plugin_id);
    }
}

fn invalid(message: &str) -> PluginError {
    PluginError::protocol("invalid_ssh_stream_args", message)
}

fn not_found() -> PluginError {
    PluginError::runtime("ssh_stream_not_found", "SSH stream not found")
}

fn required_string<'a>(args: &'a Value, field: &str) -> Result<&'a str, PluginError> {
    args[field]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid(&format!("{field} must be a non-empty string")))
}

fn timeout_arg(args: &Value, default: u64, max: u64) -> Result<Duration, PluginError> {
    let ms = match args.get("timeoutMs") {
        None => default,
        Some(n) => n
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| invalid("timeoutMs must be a positive integer"))?,
    };
    Ok(Duration::from_millis(ms.min(max)))
}

pub fn native_plugin_ssh_stream_response(
    plugin_id: &str,
    mut call: PluginHostCall,
    permissions: &PluginPermissionSet,
    registry: &SshStreamRegistry,
    router: &NodeRouter,
    runtime: &tokio::runtime::Runtime,
) -> PluginResponse {
    let request_id = std::mem::take(&mut call.request_id);
    if !permissions
        .capabilities
        .iter()
        .any(|c| c == NATIVE_PLUGIN_CAPABILITY_NETWORK_SSH_STREAM)
    {
        call.zeroize_args();
        return PluginResponse::error(
            request_id,
            PluginError::protocol(
                "plugin_ssh_stream_capability_denied",
                "sshStream requires network.ssh.stream",
            ),
        );
    }

    // Process resolvers run on a blocking worker. Use the shared SSH runtime
    // without detaching a second task that could outlive the request.
    let result = runtime.block_on(oxideterm_audit::AuditContext::scope_optional(
        oxideterm_audit::AuditContext::current_request(),
        async {
            match call.method.as_str() {
                "open" => registry.open(plugin_id, router, &call.args).await,
                "write" => registry.write(plugin_id, &call.args).await,
                "read" => registry.read(plugin_id, &call.args).await,
                "close" => registry.close(plugin_id, &call.args).await,
                _ => Err(invalid("Unsupported sshStream method")),
            }
        },
    ));
    call.zeroize_args();
    match result {
        Ok(value) => PluginResponse::sensitive_ok(request_id, value),
        Err(error) => PluginResponse::error(request_id, error),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use oxideterm_plugin_protocol::PluginResponseResult;
    use oxideterm_ssh::{SshConnectionHandle, SshConnectionRegistry};
    use tokio::io::{DuplexStream, duplex};

    pub(crate) fn duplex_stream(
        registry: &SshStreamRegistry,
        owner: &str,
    ) -> (String, DuplexStream, SshConnectionHandle) {
        let (id, _) = registry.reserve(owner).unwrap();
        let connections = SshConnectionRegistry::default();
        let terminal = ConnectionConsumer::Terminal("pane".into());
        let handle = connections.acquire(Default::default(), terminal.clone());
        let lease = connections
            .lease_consumer(
                handle.connection_id(),
                ConnectionConsumer::PortForward(id.clone()),
            )
            .unwrap();
        let (channel, peer) = duplex(64);
        registry.attach(&id, lease, Box::new(channel)).unwrap();
        connections.release(handle.connection_id(), &terminal);
        (id, peer, handle)
    }

    #[test]
    fn stream_permission_precedes_dispatch_and_forward_does_not_grant_it() {
        let registry = SshStreamRegistry::default();
        let (id, _peer, handle) = duplex_stream(&registry, "a");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let router = NodeRouter::new(Default::default());
        let permissions = PluginPermissionSet {
            capabilities: vec!["network.forward".into()],
            allowed_host_apis: vec!["sshStream.*".into()],
        };
        for (method, args) in [
            (
                "open",
                json!({"nodeId":"node", "host":"localhost", "port":80}),
            ),
            ("read", json!({"streamId":id, "timeoutMs":1})),
            ("write", json!({"streamId":id, "dataBase64":"AA=="})),
            ("close", json!({"streamId":id})),
        ] {
            let call = PluginHostCall {
                request_id: method.into(),
                namespace: "sshStream".into(),
                method: method.into(),
                args,
            };
            let response = native_plugin_ssh_stream_response(
                "a",
                call,
                &permissions,
                &registry,
                &router,
                &runtime,
            );
            let PluginResponseResult::Error { error } = response.result else {
                panic!("unauthorized {method} succeeded");
            };
            assert_eq!(error.code, "plugin_ssh_stream_capability_denied");
        }
        assert_eq!(handle.info().ref_count, 1);
    }

    #[tokio::test]
    async fn rejects_invalid_node_endpoint_and_unbounded_or_malformed_chunks() {
        let registry = SshStreamRegistry::default();
        let router = NodeRouter::new(Default::default());
        for args in [
            json!({"host":"example.org", "port":80}),
            json!({"nodeId":" ", "host":"example.org", "port":80}),
            json!({"nodeId":"node", "host":"", "port":80}),
            json!({"nodeId":"node", "host":"example.org", "port":0}),
            json!({"nodeId":"node", "host":"example.org", "port":65536}),
            json!({"nodeId":"node", "host":"example.org", "port":80, "timeoutMs":-1}),
        ] {
            assert_eq!(
                registry.open("a", &router, &args).await.unwrap_err().code,
                "invalid_ssh_stream_args"
            );
        }
        let (id, _peer, _) = duplex_stream(&registry, "a");
        for data in [
            "invalid%".to_owned(),
            STANDARD.encode(vec![0; MAX_STREAM_CHUNK_BYTES + 1]),
            STANDARD.encode(vec![0; MAX_STREAM_CHUNK_BYTES + 3]),
        ] {
            let args = json!({"streamId":id, "dataBase64":data});
            assert_eq!(
                registry.write("a", &args).await.unwrap_err().code,
                "invalid_ssh_stream_args"
            );
        }
        for max in [0, MAX_STREAM_CHUNK_BYTES + 1] {
            let args = json!({"streamId":id, "maxBytes":max});
            assert_eq!(
                registry.read("a", &args).await.unwrap_err().code,
                "invalid_ssh_stream_args"
            );
        }
    }

    #[tokio::test]
    async fn foreign_calls_cannot_consume_bytes_inject_data_or_close_the_stream() {
        let registry = SshStreamRegistry::default();
        let (id, mut peer, handle) = duplex_stream(&registry, "a");
        let args = json!({"streamId":id, "dataBase64":"AQ==", "timeoutMs":10});
        peer.write_all(&[255]).await.unwrap();
        for result in [
            registry.read("b", &args).await,
            registry.write("b", &args).await,
            registry.close("b", &args).await,
        ] {
            assert_eq!(result.unwrap_err().code, "ssh_stream_not_found");
        }
        assert_eq!(
            registry.read("a", &args).await.unwrap()["dataBase64"],
            "/w=="
        );
        assert_eq!(
            registry.close("a", &args).await.unwrap(),
            json!({"streamId":id, "closed":true})
        );
        assert_eq!(peer.read(&mut [0]).await.unwrap(), 0);
        assert_eq!(handle.info().ref_count, 0);
    }

    #[tokio::test]
    async fn quota_includes_pending_opens_and_cleanup_only_releases_the_owner() {
        let registry = SshStreamRegistry::default();
        let (id, _peer, a) = duplex_stream(&registry, "a");
        for _ in 1..16 {
            registry.reserve("a").unwrap();
        }
        let router = NodeRouter::new(Default::default());
        let args = json!({"nodeId":"node", "host":"example.org", "port":80});
        assert_eq!(
            registry.open("a", &router, &args).await.unwrap_err().code,
            "ssh_stream_limit"
        );
        let (other, mut peer, b) = duplex_stream(&registry, "b");

        let read_args = json!({"streamId":id});
        let (read, count) = tokio::join!(
            biased;
            registry.read("a", &read_args),
            async { registry.close_plugin_streams("a") },
        );
        assert_eq!(count, 16);
        assert_eq!(read.unwrap_err().code, "ssh_stream_not_found");
        assert_eq!(a.info().ref_count, 0);
        assert_eq!(b.info().ref_count, 1);
        peer.write_all(b"ok").await.unwrap();
        let read = registry
            .read("b", &json!({"streamId":other}))
            .await
            .unwrap();
        assert_eq!(read["dataBase64"], "b2s=");
        registry.shutdown("b");
        assert_eq!(b.info().ref_count, 0);
        assert_eq!(
            registry.reserve("b").unwrap_err().code,
            "ssh_stream_not_found"
        );
    }

    #[tokio::test]
    async fn concurrent_write_unblocks_peer_after_read_timeout_and_eof_is_distinct() {
        let registry = SshStreamRegistry::default();
        let (id, mut peer, handle) = duplex_stream(&registry, "a");
        assert_eq!(handle.info().ref_count, 1);
        let first = registry
            .read("a", &json!({"streamId":id, "timeoutMs":1}))
            .await
            .unwrap();
        assert_eq!(
            first,
            json!({"streamId":id,"dataBase64":"","eof":false,"timedOut":true})
        );

        let args = json!({"streamId":id, "maxBytes":2});
        // Poll read first. The peer will not answer until it receives the write.
        let (read, ()) = tokio::join!(
            biased;
            registry.read("a", &args),
            async {
                let write = json!({"streamId":id,"dataBase64":"AP8B"});
                assert_eq!(registry.write("a", &write).await.unwrap(), json!({"streamId":id,"bytesWritten":3}));
                let mut bytes = [0; 3];
                peer.read_exact(&mut bytes).await.unwrap();
                assert_eq!(bytes, [0, 255, 1]);
                peer.write_all(b"abc").await.unwrap();
                peer.shutdown().await.unwrap();
            },
        );
        assert_eq!(
            read.unwrap(),
            json!({"streamId":id,"dataBase64":"YWI=","eof":false,"timedOut":false})
        );
        assert_eq!(
            registry.read("a", &args).await.unwrap()["dataBase64"],
            "Yw=="
        );
        assert_eq!(
            registry.read("a", &args).await.unwrap(),
            json!({"streamId":id,"dataBase64":"","eof":true,"timedOut":false})
        );
    }
}
