struct AgentSession {
    transport: AgentTransport,
    info: SysInfoResult,
    grep_slot: Arc<tokio::sync::Mutex<()>>,
}

impl AgentSession {
    fn new(transport: AgentTransport, info: SysInfoResult) -> Self {
        Self {
            transport,
            info,
            grep_slot: Arc::default(),
        }
    }

    fn is_alive(&self) -> bool {
        self.transport.is_alive()
    }

    fn status(&self) -> AgentStatus {
        if self.is_alive() {
            AgentStatus::Ready {
                version: self.info.version.clone(),
                arch: self.info.arch.clone(),
                pid: self.info.pid,
            }
        } else {
            AgentStatus::Failed {
                reason: "Agent channel closed".to_string(),
            }
        }
    }

    fn supports_capability(&self, capability: &str) -> bool {
        self.info
            .capabilities
            .iter()
            .any(|available| available == capability)
    }

    async fn read_file_prefix(&self, path: &str) -> Result<zeroize::Zeroizing<Vec<u8>>, AgentError> {
        let value = self.transport.call("fs/readFilePrefix", serde_json::json!({"path": path})).await?;
        let content = zeroize::Zeroizing::new(serde_json::from_value::<String>(value)
            .map_err(|_| AgentError::Deserialize("Invalid file prefix response".into()))?);
        let bytes = zeroize::Zeroizing::new(base64::engine::general_purpose::STANDARD.decode(content.as_bytes())
            .map_err(|_| AgentError::Deserialize("Invalid file prefix bytes".into()))?);
        if bytes.len() > crate::text::FILE_PREFIX_BYTES {
            return Err(AgentError::Deserialize("File prefix exceeds limit".into()));
        }
        Ok(bytes)
    }

    async fn read_file_bytes(
        &self,
        path: &str,
    ) -> Result<(zeroize::Zeroizing<Vec<u8>>, SavedFileVersion), AgentError> {
        if !self.supports_capability("file-bytes") {
            return Err(AgentError::Deserialize(
                "Agent does not support byte-preserving file IO".into(),
            ));
        }
        let value = self
            .transport
            .call_with_timeout(
                "fs/readFile",
                serde_json::json!({ "path": path, "encoding": "base64" }),
                300,
            )
            .await?;
        let result: ReadFileResult = serde_json::from_value(value)
            .map_err(|error| AgentError::Deserialize(error.to_string()))?;
        let content = zeroize::Zeroizing::new(result.content);
        if result.encoding != "base64" || result.size > oxideterm_ide_core::MAX_EDITABLE_FILE_SIZE {
            return Err(AgentError::Deserialize("Invalid file response".into()));
        }
        let bytes = zeroize::Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(content.as_bytes())
                .map_err(|_| AgentError::Deserialize("Invalid file bytes".into()))?,
        );
        let version = SavedFileVersion {
            size_bytes: Some(result.size),
            modified_millis: Some(result.mtime as i64),
            etag: Some(result.hash),
        };
        Ok((bytes, version))
    }

    async fn write_file_bytes(
        &self,
        path: &str,
        bytes: &[u8],
        expect_hash: Option<&str>,
    ) -> Result<WriteFileResult, AgentError> {
        if !self.supports_capability("file-bytes") {
            return Err(AgentError::Deserialize(
                "Agent does not support byte-preserving file IO".into(),
            ));
        }
        self.write_bytes("fs/writeFile", path, bytes, expect_hash, None).await
    }

    async fn write_bytes(
        &self,
        method: &str,
        path: &str,
        bytes: &[u8],
        expect_hash: Option<&str>,
        create_new: Option<bool>,
    ) -> Result<WriteFileResult, AgentError> {
        let content = zeroize::Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(bytes));
        let mut params = serde_json::json!({
            "path": path, "content": &*content, "encoding": "base64", "expect_hash": expect_hash,
        });
        if let Some(create_new) = create_new {
            params["create_new"] = create_new.into();
        }
        let value = self.transport.call_with_timeout(method, params, 300).await?;
        serde_json::from_value(value).map_err(|error| AgentError::Deserialize(error.to_string()))
    }

    async fn read_file(&self, path: &str) -> Result<ReadFileResult, AgentError> {
        let value = self
            .transport
            .call("fs/readFile", serde_json::json!({ "path": path }))
            .await?;
        let mut result: ReadFileResult = serde_json::from_value(value)
            .map_err(|error| AgentError::Deserialize(error.to_string()))?;
        if result.encoding == "zstd+base64" {
            let compressed = base64::engine::general_purpose::STANDARD
                .decode(&result.content)
                .map_err(|error| {
                    AgentError::Deserialize(format!("Base64 decode error: {error}"))
                })?;
            let decompressed =
                zstd::stream::decode_all(compressed.as_slice()).map_err(|error| {
                    AgentError::Deserialize(format!("Zstd decompress error: {error}"))
                })?;
            result.content = String::from_utf8_lossy(&decompressed).into_owned();
            result.encoding = plain_encoding();
        }
        Ok(result)
    }

    async fn write_file(
        &self,
        path: &str,
        content: &str,
        expect_hash: Option<&str>,
    ) -> Result<WriteFileResult, AgentError> {
        let (content, encoding) =
            if self.supports_capability("zstd") && content.len() > AGENT_COMPRESS_THRESHOLD {
                let compressed = zstd::stream::encode_all(content.as_bytes(), 3)
                    .map_err(|error| AgentError::Serialize(error.to_string()))?;
                if compressed.len() < content.len() {
                    (
                        base64::engine::general_purpose::STANDARD.encode(compressed),
                        "zstd+base64",
                    )
                } else {
                    (content.to_string(), "plain")
                }
            } else {
                (content.to_string(), "plain")
            };

        let mut params = serde_json::json!({
            "path": path,
            "content": content,
            "encoding": encoding,
        });
        if let Some(hash) = expect_hash {
            params["expect_hash"] = serde_json::Value::String(hash.to_string());
        }

        let value = self.transport.call("fs/writeFile", params).await?;
        serde_json::from_value(value).map_err(|error| AgentError::Deserialize(error.to_string()))
    }

    async fn stat(&self, path: &str) -> Result<StatResult, AgentError> {
        let value = self
            .transport
            .call("fs/stat", serde_json::json!({ "path": path }))
            .await?;
        serde_json::from_value(value).map_err(|error| AgentError::Deserialize(error.to_string()))
    }

    async fn list_dir(&self, path: &str) -> Result<Vec<FileEntry>, AgentError> {
        let value = self
            .transport
            .call("fs/listDir", serde_json::json!({ "path": path }))
            .await?;
        serde_json::from_value(value).map_err(|error| AgentError::Deserialize(error.to_string()))
    }

    async fn create_folder(&self, path: &str) -> Result<(), AgentError> {
        self.transport
            .call(
                "fs/mkdir",
                serde_json::json!({ "path": path, "recursive": false }),
            )
            .await
            .map(|_| ())
    }

    async fn remove_item(&self, path: &str, recursive: bool) -> Result<(), AgentError> {
        self.transport
            .call(
                "fs/remove",
                serde_json::json!({ "path": path, "recursive": recursive }),
            )
            .await
            .map(|_| ())
    }

    async fn rename_item(&self, old_path: &str, new_path: &str) -> Result<(), AgentError> {
        self.transport
            .call(
                "fs/rename",
                serde_json::json!({ "old_path": old_path, "new_path": new_path }),
            )
            .await
            .map(|_| ())
    }

    async fn copy_item(&self, source_path: &str, target_path: &str) -> Result<(), AgentError> {
        self.transport
            .call(
                "fs/copy",
                serde_json::json!({
                    "source_path": source_path,
                    "target_path": target_path,
                }),
            )
            .await
            .map(|_| ())
    }

    async fn grep(
        self: &Arc<Self>,
        pattern: &str,
        path: &str,
        case_sensitive: bool,
        max_results: u32,
        include_hidden: bool,
        paths: &oxideterm_ide_core::SearchPaths,
    ) -> Result<Vec<AgentGrepMatch>, AgentError> {
        // A cancelled waiter never sends its query. Drain an already sent RPC
        // before admitting another grep on this shared, serial agent.
        let slot = self.grep_slot.clone().lock_owned().await;
        let mut params = serde_json::json!({
            "pattern": pattern,
            "path": path,
            "case_sensitive": case_sensitive,
            "max_results": max_results,
        });
        if self.supports_capability("grep-paths") {
            let (includes, excludes) = paths.relative_patterns();
            params["include_patterns"] = serde_json::json!(includes);
            params["exclude_patterns"] = serde_json::json!(excludes);
            params["include_hidden"] = serde_json::json!(include_hidden);
        }
        let session = self.clone();
        let value = tokio::spawn(async move {
            let _slot = slot;
            session.transport.call("search/grep", params).await
        })
        .await
        .map_err(|_| AgentError::ChannelClosed)??;
        serde_json::from_value(value).map_err(|error| AgentError::Deserialize(error.to_string()))
    }

    async fn symbol_index(
        &self,
        path: &str,
        max_files: Option<u32>,
    ) -> Result<SymbolIndexResult, AgentError> {
        let mut params = serde_json::json!({ "path": path });
        if let Some(max_files) = max_files {
            params["max_files"] = serde_json::json!(max_files);
        }
        let value = self.transport.call("symbols/index", params).await?;
        serde_json::from_value(value).map_err(|error| AgentError::Deserialize(error.to_string()))
    }

    async fn symbol_complete(
        &self,
        path: &str,
        prefix: &str,
        limit: Option<u32>,
    ) -> Result<Vec<SymbolInfo>, AgentError> {
        let mut params = serde_json::json!({ "path": path, "prefix": prefix });
        if let Some(limit) = limit {
            params["limit"] = serde_json::json!(limit);
        }
        let value = self.transport.call("symbols/complete", params).await?;
        serde_json::from_value(value).map_err(|error| AgentError::Deserialize(error.to_string()))
    }

    async fn symbol_definitions(
        &self,
        path: &str,
        name: &str,
    ) -> Result<Vec<SymbolInfo>, AgentError> {
        let value = self
            .transport
            .call(
                "symbols/definitions",
                serde_json::json!({ "path": path, "name": name }),
            )
            .await?;
        serde_json::from_value(value).map_err(|error| AgentError::Deserialize(error.to_string()))
    }

    async fn watch_start(&self, path: &str, ignore: Vec<String>) -> Result<(), AgentError> {
        self.transport
            .call(
                "watch/start",
                serde_json::json!({ "path": path, "ignore": ignore }),
            )
            .await?;
        Ok(())
    }

    async fn watch_stop(&self, path: &str) -> Result<(), AgentError> {
        self.transport
            .call("watch/stop", serde_json::json!({ "path": path }))
            .await?;
        Ok(())
    }

    fn subscribe_watch_events(&self) -> broadcast::Receiver<AgentWatchEvent> {
        self.transport.subscribe_watch_events()
    }

    async fn shutdown(&self) {
        self.transport.shutdown().await;
    }
}
