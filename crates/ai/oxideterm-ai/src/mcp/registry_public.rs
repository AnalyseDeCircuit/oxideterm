impl McpRuntimeState {
    fn server_for_tool(&self, name: &str) -> Option<&McpServerState> {
        if let Some((id, _)) = self.tool_index.get(name) {
            return self
                .servers
                .get(id)
                .filter(|s| s.status == McpServerStatus::Connected);
        }
        // A new tool may not be indexed yet. Only its namespace can discover it.
        let counts = connected_name_counts(&self.servers);
        self.servers
            .values()
            .filter(|s| s.status == McpServerStatus::Connected)
            .filter_map(|server| {
                let prefix = format!("mcp::{}::", server_namespace(server, &counts));
                name.starts_with(&prefix).then_some((prefix.len(), server))
            })
            .max_by_key(|(len, _)| *len)
            .map(|(_, server)| server)
    }
}

impl McpRegistry {
    pub fn new(key_store: AiProviderKeyStore) -> Self {
        Self {
            state: Arc::new(RwLock::new(McpRuntimeState::default())),
            processes: Arc::new(McpProcessOwner::default()),
            key_store,
        }
    }

    pub async fn connect_all_values(&self, configs: &[Value]) {
        self.synchronize_values(configs).await;
    }

    pub async fn synchronize_values(&self, configs: &[Value]) {
        let parsed = configs
            .iter()
            .filter_map(|value| McpServerConfig::deserialize(value).ok())
            .collect::<Vec<_>>();
        self.synchronize_configs(parsed).await;
    }

    pub async fn synchronize_configs(&self, configs: Vec<McpServerConfig>) {
        let desired_ids = configs
            .iter()
            .map(|config| config.id.clone())
            .collect::<std::collections::HashSet<_>>();
        {
            let mut state = self.state.write();
            state.server_order = configs.iter().map(|config| config.id.clone()).collect();
        }
        let existing_ids = self
            .state
            .read()
            .servers
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for id in existing_ids {
            let should_remove = !desired_ids.contains(&id)
                || configs
                    .iter()
                    .find(|config| config.id == id)
                    .is_some_and(|config| !config.enabled);
            if should_remove {
                self.disconnect_and_remove(&id).await;
            }
        }

        let connect_tasks = configs
            .into_iter()
            .filter(|config| config.enabled)
            .map(|config| {
                let needs_reconnect = {
                    let state = self.state.read();
                    state.servers.get(&config.id).is_some_and(|current| {
                        *current.rpc.config != config
                            && matches!(
                                current.status,
                                McpServerStatus::Connecting | McpServerStatus::Connected
                            )
                    })
                };
                let registry = self.clone();
                let task: BoxFuture<'static, ()> = async move {
                    if needs_reconnect {
                        registry.disconnect(&config.id).await;
                    }
                    registry.connect(config).await;
                }
                .boxed();
                task
            })
            .collect::<Vec<_>>();
        futures_util::future::join_all(connect_tasks).await;
    }

    pub async fn disconnect_all(&self) {
        let ids = self
            .state
            .read()
            .servers
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for id in ids {
            self.disconnect(&id).await;
        }
    }

    /// Stops every managed MCP process before the application runtime shuts down.
    pub async fn shutdown(&self) {
        self.disconnect_all().await;
        // Also close processes that have not yet been attached to server state.
        self.processes.stop_all().await;
    }

    pub fn tool_definitions(&self) -> Vec<AiToolDefinition> {
        let state = self.state.read();
        let mut definitions = vec![
            AiToolDefinition {
                name: "list_mcp_resources".to_string(),
                description: "List resources from connected MCP servers.".to_string(),
                parameters: serde_json::json!({ "type": "object", "properties": {} }),
            },
            AiToolDefinition {
                name: "read_mcp_resource".to_string(),
                description: "Read one MCP resource by server_id and URI.".to_string(),
                parameters: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "server_id": { "type": "string" },
                        "uri": { "type": "string" },
                    },
                    "required": ["server_id", "uri"],
                }),
            },
        ];
        let counts = connected_name_counts(&state.servers);
        definitions.extend(
            ordered_servers(&state)
                .into_iter()
                .filter(|server| server.status == McpServerStatus::Connected)
                .flat_map(|server| {
                    let namespace = server_namespace(server, &counts);
                    server.tools.value.iter().map(move |tool| AiToolDefinition {
                        name: format!("mcp::{namespace}::{}", tool.name),
                        description: format!(
                            "[MCP: {}] {}",
                            server.rpc.config.name,
                            tool.description.as_deref().unwrap_or(&tool.name)
                        ),
                        parameters: tool.input_schema.clone(),
                    })
                }),
        );
        definitions
    }

    pub async fn resources(&self) -> Vec<(McpResource, String, String)> {
        let stale_server_ids = {
            let state = self.state.read();
            state
                .servers
                .iter()
                .filter(|(_, server)| {
                    server.status == McpServerStatus::Connected
                        && server
                            .rpc
                            .protocol
                            .as_ref()
                            .is_some_and(McpProtocol::is_modern)
                        && server
                            .rpc
                            .capabilities
                            .as_ref()
                            .is_some_and(|cap| cap.resources.is_some())
                        && !server.resources.is_fresh()
                })
                .map(|(server_id, _)| server_id.clone())
                .collect::<Vec<_>>()
        };
        for server_id in stale_server_ids {
            let _ = self.refresh_resources(&server_id).await;
        }
        let state = self.state.read();
        ordered_servers(&state)
            .into_iter()
            .filter(|server| server.status == McpServerStatus::Connected)
            .flat_map(|server| {
                server.resources.value.iter().cloned().map(|resource| {
                    (
                        resource,
                        server.rpc.config.id.clone(),
                        server.rpc.config.name.clone(),
                    )
                })
            })
            .collect()
    }

    pub fn snapshots(&self) -> Vec<McpServerStateSnapshot> {
        let state = self.state.read();
        ordered_servers(&state)
            .into_iter()
            .map(McpServerState::snapshot)
            .collect()
    }

    pub async fn connect_config(&self, config: McpServerConfig) {
        self.connect(config).await;
    }

    pub async fn disconnect_server(&self, server_id: &str) {
        self.disconnect(server_id).await;
    }

    pub fn has_auth_token(&self, server_id: &str) -> bool {
        self.key_store.has_provider_key(&format!("mcp:{server_id}"))
    }

    pub fn store_auth_token(
        &self,
        server_id: &str,
        token: Zeroizing<String>,
    ) -> anyhow::Result<()> {
        self.key_store
            .store_provider_key(&format!("mcp:{server_id}"), token)
    }

    pub fn delete_auth_token(&self, server_id: &str) -> anyhow::Result<()> {
        self.key_store
            .delete_provider_key(&format!("mcp:{server_id}"))
    }

    pub async fn call_prefixed_tool(
        &self,
        prefixed_name: &str,
        args: Value,
    ) -> Result<McpCallToolResult, McpError> {
        let missing =
            || McpError::Message(format!("No MCP server found for tool: {prefixed_name}"));
        let (server_id, generation, refresh) = {
            let state = self.state.read();
            let server = state.server_for_tool(prefixed_name).ok_or_else(missing)?;
            let stale = server
                .rpc
                .protocol
                .as_ref()
                .is_some_and(McpProtocol::is_modern)
                && server
                    .rpc
                    .capabilities
                    .as_ref()
                    .is_some_and(|cap| cap.tools.is_some())
                && !server.tools.is_fresh();
            (
                server.rpc.config.id.clone(),
                server.rpc.generation,
                stale.then(|| server.tool_refresh.clone()),
            )
        };
        if let Some(refresh) = refresh {
            self.refresh_tool_catalog(&server_id, refresh).await?;
        }
        // Recheck the exact binding after each await; a reconnect or rename must not retarget a call.
        let resolve = || {
            let state = self.state.read();
            let (owner, name) = state.tool_index.get(prefixed_name).ok_or_else(missing)?;
            let server = state
                .servers
                .get(owner)
                .filter(|server| {
                    owner == &server_id
                        && server.rpc.generation == generation
                        && server.status == McpServerStatus::Connected
                })
                .ok_or_else(missing)?;
            Ok::<_, McpError>((server.rpc.clone(), name.clone()))
        };
        let (server, original_name) = resolve()?;
        let mut params = serde_json::json!({ "name": original_name });
        params["arguments"] = if args.is_object() {
            args
        } else {
            serde_json::json!({})
        };
        let mut result = self.call_tool(&server, &params).await;
        if matches!(
            result,
            Err(McpError::Rpc {
                code: MCP_HEADER_MISMATCH,
                ..
            })
        ) && server.protocol.as_ref().is_some_and(McpProtocol::is_modern)
            && server.resolved_transport == Some(McpEffectiveTransport::StreamableHttp)
        {
            // A header mismatch may mean the tool schema changed between list and call.
            let refresh = {
                let mut state = self.state.write();
                let current = state.servers.get_mut(&server_id).ok_or_else(missing)?;
                Arc::ptr_eq(&current.rpc.headers, &server.headers).then(|| {
                    current.tools.hint.ttl_ms = 0;
                    current.tool_refresh.clone()
                })
            };
            if let Some(refresh) = refresh {
                self.refresh_tool_catalog(&server_id, refresh).await?;
            }
            let (refreshed, name) = resolve()?;
            if name != original_name {
                return Err(missing());
            }
            result = self.call_tool(&refreshed, &params).await;
        }
        if result
            .as_ref()
            .err()
            .is_some_and(McpError::is_connection_failure)
        {
            self.apply_runtime_error(
                &server_id,
                generation,
                result.as_ref().err().unwrap().to_string(),
            )
            .await;
        }
        result
    }

    pub async fn read_resource(
        &self,
        server_id: &str,
        uri: &str,
    ) -> Result<Vec<McpResourceContent>, McpError> {
        let server = {
            let state = self.state.read();
            let server = state
                .servers
                .get(server_id)
                .filter(|server| server.status == McpServerStatus::Connected)
                .ok_or_else(|| McpError::NotConnected(server_id.to_owned()))?;
            if let Some(cache) = server
                .resource_content_cache
                .get(uri)
                .filter(|cache| cache.is_fresh())
            {
                return Ok(cache.value.clone());
            }
            server.rpc.clone()
        };
        let generation = server.generation;
        let result = self.read_resource_inner(&server, uri).await;
        if result
            .as_ref()
            .err()
            .is_some_and(McpError::is_connection_failure)
        {
            self.apply_runtime_error(
                server_id,
                generation,
                result.as_ref().err().unwrap().to_string(),
            )
            .await;
        }
        result
    }

    pub async fn refresh_tools(&self, server_id: &str) -> Result<(), McpError> {
        let refresh = {
            let state = self.state.read();
            let server = state
                .servers
                .get(server_id)
                .filter(|server| server.status == McpServerStatus::Connected)
                .ok_or_else(|| McpError::NotConnected(server_id.to_owned()))?;
            if !server
                .rpc
                .capabilities
                .as_ref()
                .is_some_and(|cap| cap.tools.is_some())
            {
                return Ok(());
            }
            server.tool_refresh.clone()
        };
        self.refresh_tool_catalog(server_id, refresh).await
    }

    async fn refresh_tool_catalog(
        &self,
        server_id: &str,
        refresh: ToolRefresh,
    ) -> Result<(), McpError> {
        // Concurrent callers share just this request, including failures and zero-TTL results.
        refresh
            .get_or_init(|| self.load_tool_catalog(server_id, &refresh))
            .await
            .clone()
    }

    async fn load_tool_catalog(
        &self,
        server_id: &str,
        refresh: &ToolRefresh,
    ) -> Result<(), McpError> {
        loop {
            let (server, revision) = {
                let state = self.state.read();
                let current = state
                    .servers
                    .get(server_id)
                    .filter(|s| {
                        s.status == McpServerStatus::Connected
                            && Arc::ptr_eq(&s.tool_refresh, refresh)
                    })
                    .ok_or_else(|| McpError::NotConnected(server_id.to_owned()))?;
                (current.rpc.clone(), current.tools_revision)
            };
            let result = self.list_tools(&server).await;
            let error = {
                let mut state = self.state.write();
                let current = state
                    .servers
                    .get_mut(server_id)
                    .filter(|s| {
                        s.status == McpServerStatus::Connected
                            && s.rpc.generation == server.generation
                    })
                    .ok_or_else(|| McpError::NotConnected(server_id.to_owned()))?;
                // A list_changed notification during pagination invalidates the entire response.
                if current.tools_revision != revision && result.is_ok() {
                    continue;
                }
                current.tool_refresh = ToolRefresh::default();
                match result {
                    Ok(tools) => {
                        current.install_tools(tools);
                        rebuild_tool_index(&mut state);
                        return Ok(());
                    }
                    Err(error) => error,
                }
            };
            if error.is_connection_failure() {
                self.apply_runtime_error(server_id, server.generation, error.to_string())
                    .await;
            }
            return Err(error);
        }
    }

    pub async fn refresh_resources(&self, server_id: &str) -> Result<(), McpError> {
        let server = self.connected_server(server_id)?;
        let generation = server.generation;
        if server
            .capabilities
            .as_ref()
            .and_then(|capabilities| capabilities.resources.as_ref())
            .is_none()
        {
            return Ok(());
        }
        let resources = self.list_resources(&server).await?;
        let mut state = self.state.write();
        if let Some(current) = state.servers.get_mut(server_id)
            && current.status == McpServerStatus::Connected
            && current.rpc.generation == generation
        {
            current.install_resources(resources);
        }
        Ok(())
    }
}
