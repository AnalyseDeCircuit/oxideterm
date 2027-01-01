// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl PluginWorkspaceEntity {
    pub fn start_oxide_import(
        &mut self,
        store: oxideterm_connections::ConnectionStore,
        plugin_id: String,
        request_id: String,
        bytes: Vec<u8>,
        password: Zeroizing<String>,
        options: oxideterm_plugin_host_api::sync::NativePluginOxideImportOptions,
        progress_registration_id: Option<String>,
        response_tx: std::sync::mpsc::Sender<plugin_runtime::PluginResponse>,
    ) {
        if self.release_shutdown_started {
            // Dropping these owned inputs also erases the zeroizing password.
            let _ = response_tx.send(plugin_workspace_released_response(request_id));
            return;
        }
        let operation_id = self.next_oxide_import_id;
        self.next_oxide_import_id = self.next_oxide_import_id.wrapping_add(1).max(1);
        let oxideterm_plugin_host_api::sync::NativePluginOxideImportOptions {
            oxide_options,
            import_app_settings,
            selected_app_settings_sections,
            import_plugin_settings,
            selected_plugin_ids,
            import_quick_commands,
            quick_command_strategy,
        } = options;
        self.oxide_import_contexts.insert(
            operation_id,
            PluginOxideImportContext {
                plugin_id: Arc::from(plugin_id),
                progress_registration_id: progress_registration_id.map(Arc::from),
                request_id,
                options: NativePluginOxidePostImportOptions {
                    import_app_settings,
                    selected_app_settings_sections,
                    import_plugin_settings,
                    selected_plugin_ids,
                    import_quick_commands,
                    quick_command_strategy,
                },
                response_tx,
            },
        );

        let delivery_tx = self.oxide_import_delivery_tx.clone();
        std::thread::spawn(move || {
            let mut store = store;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                oxideterm_plugin_host_api::sync::native_plugin_apply_oxide_import_core_with_progress(
                    &mut store,
                    &bytes,
                    &password,
                    oxide_options,
                    |stage, current, total| {
                        let _ = delivery_tx.send(
                            NativePluginOxideImportWorkerMessage::Progress {
                                operation_id,
                                stage: stage.to_string(),
                                current,
                                total,
                            },
                        );
                    },
                )
            }))
            .map_err(|_| ())
            .and_then(|result| {
                result
                    .map(|envelope| NativePluginOxideImportCoreResult { store, envelope })
                    .map_err(|error| {
                        // Import errors may include paths or decrypted payload details.
                        let _sensitive_error = Zeroizing::new(error);
                    })
            });
            let _ = delivery_tx.send(NativePluginOxideImportWorkerMessage::Done {
                operation_id,
                result,
            });
        });
    }

    pub fn take_oxide_import_intents(&mut self) -> VecDeque<PluginOxideImportIntent> {
        std::mem::take(&mut self.oxide_import_intents)
    }

    // Only the first two FIFO entries may own an archive or staging tree.
    // Progress and completion belong to a ticket, not a reusable plugin ID.
    pub fn prepare_install_queue(&mut self, settings: &std::path::Path) {
        if self.release_shutdown_started {
            return;
        }
        for index in 0..self.manager_state.install_queue.len().min(2) {
            let request = &mut self.manager_state.install_queue[index];
            if request.preparation.is_some() {
                continue;
            }
            self.manager_state.next_ticket += 1;
            let ticket = self.manager_state.next_ticket;
            let cancel = tokio_util::sync::CancellationToken::new();
            request.preparation = Some(plugin_manager::Preparation {
                ticket,
                cancel: cancel.clone(),
                progress: None,
                ready: None,
            });
            let id = request.expected_id.clone();
            let url = std::mem::take(&mut *request.download_url);
            let url = Zeroizing::new(url);
            let checksum = request.checksum.take();
            let release = request.release.take();
            let settings = settings.to_owned();
            let catalog = self.registry.install_catalog();
            let tx = self.manager_delivery_tx.clone();
            let audit = plugin_management_audit(id.as_deref(), "plugin_prepare");
            self.spawn_owned_task(async move {
                let result = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => {
                        audit.finish(oxideterm_audit::AuditOutcome::Cancelled,
                            oxideterm_audit::AuditEvidence::Lifecycle,None,None);
                        return;
                    },
                    result = plugin_host::NativePluginRegistry::prepare_plugin_url(
                        settings, id, release, url.trim(), checksum.as_deref(), catalog,
                        |received,total| {
                            let _ = tx.send(plugin_manager::NativePluginManagerDelivery::DownloadProgress {
                                ticket, received, total
                            });
                        }) => result,
                };
                audit.finish(if result.is_ok() { oxideterm_audit::AuditOutcome::Succeeded }
                    else { oxideterm_audit::AuditOutcome::Failed },
                    oxideterm_audit::AuditEvidence::Protocol,None,None);
                let _ = tx.send(plugin_manager::NativePluginManagerDelivery::Prepared {ticket, result});
            });
        }
    }

    pub fn take_next_package_install(
        &mut self,
    ) -> Option<(plugin_host::PreparedPluginInstall, bool)> {
        if self.release_shutdown_started
            || self.manager_operation_in_flight()
            || self.manager_state.pending_overwrite.is_some()
        {
            return None;
        }
        let front = self.manager_state.install_queue.front_mut()?;
        let ready = &mut front.preparation.as_mut()?.ready;
        let package = ready.as_ref()?;
        let existing = package.replaces_existing()
            || self
                .registry
                .plugins()
                .iter()
                .any(|p| p.manifest.id == package.id());
        if !front.overwrite && existing {
            self.manager_state.pending_overwrite =
                Some(plugin_manager::NativePluginPendingOverwrite {
                    plugin_id: package.id().to_owned(),
                    expected_id: front.expected_id.clone(),
                });
            return None;
        }
        let package = ready.take()?;
        self.manager_state.install_queue.pop_front();
        Some((package, existing))
    }

    pub fn commit_prepared_install(
        &mut self,
        package: plugin_host::PreparedPluginInstall,
        overwrite: bool,
        retired_desktops: Vec<std::thread::JoinHandle<()>>,
    ) {
        self.manager_operation_in_flight = true;
        let id = package.id().to_owned();
        self.mark_package_install(Some(&id));
        if overwrite {
            self.remote_desktop_install_pending.insert(id.clone());
        }
        #[cfg(windows)]
        let retired_desktops = self.retire_x11_for_install(Some(&id), overwrite, retired_desktops);
        let delivery_tx = self.manager_delivery_tx.clone();
        let mut audit = plugin_management_audit(
            Some(&id),
            if overwrite {
                "plugin_upgrade"
            } else {
                "plugin_install"
            },
        );
        self.spawn_owned_task(async move {
            let result = tokio::task::spawn_blocking(move || {
                for worker in retired_desktops {
                    let _ = worker.join();
                }
                package.commit(overwrite)
            })
            .await;
            let outcome = match result {
                Ok(Ok(receipt)) => {
                    audit.summary(&id);
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Succeeded,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                    plugin_manager::NativePluginInstallOutcome::Installed(receipt)
                }
                error => {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                    plugin_manager::NativePluginInstallOutcome::Failed(if error.is_err() {
                        plugin_host::PackageFailure::Internal
                    } else {
                        plugin_host::PackageFailure::Storage
                    })
                }
            };
            let _ = delivery_tx.send(plugin_manager::NativePluginManagerDelivery::Install {
                expected_id: Some(id),
                outcome,
            });
        });
    }

    fn install_error(
        &mut self,
        id: Option<String>,
        failure: plugin_host::PackageFailure,
        i18n: &I18n,
    ) {
        use plugin_host::PackageFailure::*;
        if let Some(id) = id {
            self.manager_state.failed_install_ids.insert(id);
        }
        let message = match failure {
            Network => i18n.t("plugin.install_network_error"),
            Timeout => i18n.t("plugin.install_timeout"),
            TooLarge => i18n.t("plugin.install_too_large"),
            Integrity => i18n.t("plugin.install_integrity_error"),
            Invalid => i18n.t("plugin.install_invalid_package"),
            Incompatible => i18n.t("plugin.install_incompatible"),
            Storage => i18n.t("plugin.install_storage_error"),
            Internal => i18n.t("plugin.install_error"),
        };
        self.manager_state.operation_status =
            plugin_manager::NativePluginManagerOperationStatus::Error(message);
    }

    pub fn start_marketplace_load(&mut self) -> bool {
        if self.manager_state.marketplace_load_state
            == plugin_manager::NativePluginMarketplaceLoadState::Loading
            || self.release_shutdown_started
        {
            return false;
        }
        let cached = self.manager_state.marketplace_load_state
            == plugin_manager::NativePluginMarketplaceLoadState::Cached;
        self.manager_state.marketplace_load_state =
            plugin_manager::NativePluginMarketplaceLoadState::Loading;
        let delivery_tx = self.manager_delivery_tx.clone();
        let settings_path = self.registry.config_path().with_file_name("settings.json");
        let installed_ids = self
            .registry
            .plugins()
            .iter()
            .map(|plugin| plugin.manifest.id.clone())
            .collect::<Vec<_>>();
        self.manager_state.pending_histories.clear();
        self.manager_state.failed_histories.clear();
        self.manager_state.history_page_ids.clear();
        if let Some(cancellation) = self.catalog_history_cancellation.take() {
            cancellation.cancel();
        }
        self.spawn_owned_task(async move {
            if cached {
                // Opening the marketplace after startup should not issue a second
                // network request or rewrite the same catalog.
                match plugin_host::NativePluginRegistry::cached_official_catalog(
                    &settings_path,
                    &installed_ids,
                ) {
                    Ok(Some(registry)) => {
                        let _ = delivery_tx.send(
                            plugin_manager::NativePluginManagerDelivery::LoadMarketplace(Some(
                                registry,
                            )),
                        );
                        return;
                    }
                    Ok(None) => {}
                    Err(error) => drop(Zeroizing::new(error)),
                }
            }
            use plugin_host::NativePluginRegistry as Registry;
            use plugin_manager::NativePluginManagerDelivery as Delivery;
            // Metadata requests have their own timeouts; never use the helper
            // activation deadline for a catalog and every installed history.
            let delivery = match Registry::fetch_official_plugin_registry().await {
                Ok(mut index) => {
                    let _deadline = tokio::time::timeout(
                        Duration::from_secs(20),
                        Registry::hydrate_registry_histories(
                            &settings_path,
                            &mut index,
                            &installed_ids,
                        ),
                    )
                    .await;
                    let saved = tokio::task::spawn_blocking(move || {
                        let persisted = Registry::cache_marketplace_refresh(
                            &settings_path,
                            &index,
                            &installed_ids,
                        )
                        .is_ok();
                        (index, persisted)
                    })
                    .await;
                    match saved {
                        Ok((index, true)) => Delivery::LoadMarketplace(Some(index)),
                        Ok((index, false)) => Delivery::PreviewMarketplace(index),
                        Err(_) => Delivery::LoadMarketplace(None),
                    }
                }
                Err(_) => Delivery::LoadMarketplace(None),
            };
            let _ = delivery_tx.send(delivery);
        });
        true
    }

    pub fn start_catalog_history_load(&mut self, ids: Vec<String>) {
        if self.release_shutdown_started {
            return;
        }
        if ids != self.manager_state.history_page_ids {
            if let Some(cancellation) = self.catalog_history_cancellation.take() {
                cancellation.cancel();
            }
            self.manager_state.pending_histories.clear();
            self.manager_state.history_page_ids = ids.clone();
        }
        let installed = self
            .registry
            .plugins()
            .iter()
            .map(|plugin| plugin.manifest.id.as_str())
            .collect::<HashSet<_>>();
        let page = ids.iter().map(String::as_str).collect::<HashSet<_>>();
        let mut evicted = Vec::new();
        for entry in &mut self.manager_state.marketplace_entries {
            if entry.history.is_some()
                && !entry.history_pending()
                && !page.contains(entry.id.as_str())
                && !installed.contains(&entry.id.as_str())
            {
                evicted.push(entry.id.clone());
                *entry = plugin_host::NativePluginRegistry::registry_summary(entry);
            }
        }
        for id in evicted {
            self.manager_state.invalidate_history(&id);
        }
        let expected = self
            .manager_state
            .marketplace_entries
            .iter()
            .filter(|entry| {
                page.contains(entry.id.as_str())
                    && entry.history_pending()
                    && !self.manager_state.pending_histories.contains(&entry.id)
                    && !self.manager_state.failed_histories.contains(&entry.id)
            })
            .cloned()
            .collect::<Vec<_>>();
        if expected.is_empty() {
            return;
        }
        self.manager_state
            .pending_histories
            .extend(expected.iter().map(|entry| entry.id.clone()));
        let settings = self.registry.config_path().with_file_name("settings.json");
        let tx = self.manager_delivery_tx.clone();
        let cancellation = self
            .catalog_history_cancellation
            .get_or_insert_with(tokio_util::sync::CancellationToken::new)
            .clone();
        self.spawn_owned_task(async move {
            tokio::select! {
                _ = cancellation.cancelled() => {},
                _ = plugin_host::NativePluginRegistry::visit_histories(&settings,expected,|entry,result| {
                    let id = entry.id.clone();
                    let _ = tx.send(plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                        expected: vec![entry],results: vec![(id,result)]
                    });
                }) => {},
            }
        });
    }

    pub fn retry_history(&mut self, id: &str) {
        if self.manager_state.failed_histories.remove(id) {
            self.start_catalog_history_load(self.manager_state.history_page_ids.clone());
        }
    }

    pub fn start_compatibility_refresh(&mut self) {
        // The owned fetch is cancelled with this entity; offline startup uses the last cache.
        if !self.registry.plugins().is_empty() && self.start_marketplace_load() {
            self.compatibility_refresh_pending = true;
        }
    }

    #[cfg(windows)]
    pub(super) fn retire_x11_for_install(
        &mut self,
        id: Option<&str>,
        overwrite: bool,
        workers: Vec<std::thread::JoinHandle<()>>,
    ) -> Vec<std::thread::JoinHandle<()>> {
        let provider = plugin_host::NativePluginRegistry::VCXSRV_ID;
        if overwrite && id.is_none_or(|id| id == provider) {
            self.remote_desktop_install_pending.insert(provider.into());
            return self.retire_x11_for_change(id, workers);
        }
        workers
    }

    pub fn start_managed_package_install(
        &mut self,
        settings_path: PathBuf,
        expected_id: String,
        checksum: String,
        package_bytes: Zeroizing<Vec<u8>>,
        overwrite: bool,
        cancellation: tokio_util::sync::CancellationToken,
        retired_desktops: Vec<std::thread::JoinHandle<()>>,
    ) -> Option<
        tokio::sync::oneshot::Receiver<Result<plugin_host::NativePluginUrlInstallResult, String>>,
    > {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return None;
        }
        self.manager_operation_in_flight = true;
        self.remote_desktop_install_pending = self
            .registry
            .remote_desktop_providers()
            .into_iter()
            .filter(|provider| overwrite && expected_id == provider.id)
            .map(|provider| provider.id)
            .collect();
        if overwrite
            && matches!(
                expected_id.as_str(),
                "com.oxideterm.terminal.mosh" | "com.oxideterm.terminal.et"
            )
        {
            self.remote_desktop_install_pending
                .insert(expected_id.clone());
        }
        self.mark_package_install(Some(&expected_id));
        #[cfg(windows)]
        let retired_desktops =
            self.retire_x11_for_install(Some(&expected_id), overwrite, retired_desktops);
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let audit = plugin_management_audit(
            Some(&expected_id),
            if overwrite {
                "plugin_upgrade"
            } else {
                "plugin_install"
            },
        );
        self.spawn_owned_task(async move {
            if !retired_desktops.is_empty() {
                let _ = tokio::task::spawn_blocking(move || {
                    for worker in retired_desktops {
                        let _ = worker.join();
                    }
                })
                .await;
            }
            if cancellation.is_cancelled() {
                audit.finish(
                    oxideterm_audit::AuditOutcome::Cancelled,
                    oxideterm_audit::AuditEvidence::Lifecycle,
                    None,
                    None,
                );
                let _ =
                    result_tx.send(Err(NATIVE_PLUGIN_MANAGED_INSTALL_CANCELLED_CODE.to_owned()));
                return;
            }
            // The package bytes stay zeroizing while the registry validates and extracts them.
            let result = plugin_host::NativePluginRegistry::install_managed_plugin_package(
                &settings_path,
                &expected_id,
                Some(&checksum),
                &package_bytes,
                overwrite,
            );
            audit.finish(
                if result.is_ok() {
                    oxideterm_audit::AuditOutcome::Succeeded
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                },
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
            let _ = result_tx.send(result);
        });
        Some(result_rx)
    }

    pub fn finish_managed_package_install(
        &mut self,
        settings_path: &Path,
        installed: bool,
        cx: &mut Context<Self>,
    ) {
        self.manager_operation_in_flight = false;
        self.manager_state.active_install = None;
        self.remote_desktop_install_pending.clear();
        if installed {
            self.replace_registry(
                plugin_host::NativePluginRegistry::discover(settings_path),
                cx,
            );
            return;
        }
        #[cfg(windows)]
        self.sync_x11_runtime();
    }

    pub fn start_local_package_inspect(&mut self, path: PathBuf) -> bool {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return false;
        }
        self.manager_operation_in_flight = true;
        let source_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| path.display().to_string());
        let delivery_tx = self.manager_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let result = tokio::task::spawn_blocking(move || {
                plugin_host::NativePluginRegistry::read_and_inspect_plugin_package_file(&path)
                    .map(|(bytes, preview)| (Zeroizing::new(bytes), preview))
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result);
            let _ = delivery_tx.send(
                plugin_manager::NativePluginManagerDelivery::LocalPackageInspected {
                    source_name,
                    result,
                },
            );
        });
        true
    }

    /// Reserve the installer before retiring any running providers. An active
    /// install is itself part of the gate, so check it only before claiming it.
    pub fn begin_local_package_install(
        &mut self,
        i18n: &I18n,
    ) -> Option<plugin_manager::NativePluginPendingLocalInstall> {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return None;
        }
        let pending = self.manager_state.pending_local_install.take()?;
        self.manager_operation_in_flight = true;
        self.manager_state.active_install = Some(plugin_manager::NativePluginInstallTarget {
            expected_id: Some(pending.preview.manifest.id.clone()),
            name: Some(pending.preview.manifest.name.clone()),
        });
        self.manager_state.operation_status =
            plugin_manager::NativePluginManagerOperationStatus::Busy(i18n.t("plugin.installing"));
        self.manager_state.section_list_state.splice(0..1, 1);
        Some(pending)
    }

    pub fn commit_local_package_install(
        &mut self,
        settings_path: PathBuf,
        pending: plugin_manager::NativePluginPendingLocalInstall,
        retired_desktops: Vec<std::thread::JoinHandle<()>>,
    ) {
        let expected_id = pending.preview.manifest.id;
        let sha256 = pending.preview.sha256;
        let package_bytes = pending.package_bytes;
        let overwrite = pending.installed_version.is_some();
        self.remote_desktop_install_pending = self
            .registry
            .plugins()
            .iter()
            .filter(|plugin| plugin.manifest.id == expected_id)
            .filter(|plugin| {
                plugin.manifest.runtime.as_ref().is_some_and(|runtime| {
                    runtime.kind == plugin_host::NativePluginRuntimeKind::RemoteDesktop
                })
            })
            .map(|plugin| plugin.manifest.id.clone())
            .collect();
        if matches!(
            expected_id.as_str(),
            "com.oxideterm.terminal.mosh" | "com.oxideterm.terminal.et"
        ) {
            self.remote_desktop_install_pending
                .insert(expected_id.clone());
        }
        #[cfg(windows)]
        let retired_desktops =
            self.retire_x11_for_install(Some(&expected_id), overwrite, retired_desktops);
        let delivery_tx = self.manager_delivery_tx.clone();
        let mut audit = plugin_management_audit(
            Some(expected_id.as_str()),
            if overwrite {
                "plugin_local_upgrade"
            } else {
                "plugin_local_install"
            },
        );
        self.spawn_owned_task(async move {
            if !retired_desktops.is_empty() {
                let _ = tokio::task::spawn_blocking(move || {
                    for worker in retired_desktops {
                        let _ = worker.join();
                    }
                })
                .await;
            }
            let result = tokio::task::spawn_blocking(move || {
                plugin_host::NativePluginRegistry::install_plugin_package_from_bytes(
                    &settings_path,
                    &package_bytes,
                    Some(&sha256),
                    overwrite,
                )
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result);
            match &result {
                Ok(installed) => {
                    audit.summary(&installed.manifest.id);
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Succeeded,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
                Err(_) => {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
            }
            let _ = delivery_tx.send(
                plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled {
                    plugin_id: expected_id,
                    result,
                },
            );
        });
    }

    pub fn start_update_check(
        &mut self,
        registry_url: Zeroizing<String>,
        installed: Vec<plugin_host::NativePluginInstalledInfo>,
    ) -> bool {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return false;
        }
        self.manager_operation_in_flight = true;
        let delivery_tx = self.manager_delivery_tx.clone();
        let settings_path = self.registry.config_path().with_file_name("settings.json");
        self.spawn_owned_task(async move {
            let result =
                match plugin_host::NativePluginRegistry::fetch_plugin_registry(registry_url.trim())
                    .await
                {
                    Ok(mut index) => {
                        let ids = installed
                            .iter()
                            .map(|plugin| plugin.id.clone())
                            .collect::<Vec<_>>();
                        plugin_host::NativePluginRegistry::hydrate_registry_histories(
                            &settings_path,
                            &mut index,
                            &ids,
                        )
                        .await;
                        Some(plugin_host::NativePluginRegistry::check_plugin_updates(
                            index, &installed,
                        ))
                    }
                    Err(error) => {
                        // Registry errors may echo credential-bearing URLs.
                        drop(Zeroizing::new(error));
                        None
                    }
                };
            let _ = delivery_tx.send(plugin_manager::NativePluginManagerDelivery::CheckUpdates(
                result,
            ));
        });
        true
    }

    pub fn apply_manager_deliveries(
        &mut self,
        settings_path: &std::path::Path,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> (bool, Vec<PathBuf>) {
        let mut bootstrap_runtime = false;
        let mut imported_backgrounds = Vec::new();
        while let Some(delivery) = self.manager_deliveries.pop_front() {
            #[cfg(windows)]
            let install_finished = matches!(
                &delivery,
                plugin_manager::NativePluginManagerDelivery::Install { .. }
                    | plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled { .. }
            );
            if let plugin_manager::NativePluginManagerDelivery::Install {
                outcome:
                    plugin_manager::NativePluginInstallOutcome::Installed(
                        plugin_host::PluginInstallReceipt { result, .. },
                    ),
                ..
            }
            | plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled {
                result: Ok(result),
                ..
            } = &delivery
            {
                imported_backgrounds.extend_from_slice(&result.imported_backgrounds);
            }
            bootstrap_runtime |= self.apply_manager_delivery(delivery, settings_path, i18n, cx);
            #[cfg(windows)]
            if install_finished {
                self.sync_x11_runtime();
            }
        }
        (bootstrap_runtime, imported_backgrounds)
    }

    pub(super) fn apply_manager_delivery(
        &mut self,
        delivery: plugin_manager::NativePluginManagerDelivery,
        settings_path: &std::path::Path,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        match delivery {
            plugin_manager::NativePluginManagerDelivery::CatalogHistories { expected, results } => {
                for (id, result) in results {
                    if !self.manager_state.history_page_ids.contains(&id) {
                        continue;
                    }
                    let Some(original) = expected.iter().find(|entry| entry.id == id) else {
                        continue;
                    };
                    let Some(entry) = self
                        .manager_state
                        .marketplace_entries
                        .iter_mut()
                        .find(|entry| entry.id == id && entry.history == original.history)
                    else {
                        continue;
                    };
                    self.manager_state.pending_histories.remove(&id);
                    match result {
                        Ok(history) => {
                            *entry = history;
                            self.manager_state.failed_histories.remove(&id);
                            self.manager_state.invalidate_history(&id);
                        }
                        Err(error) => {
                            drop(Zeroizing::new(error));
                            self.manager_state.failed_histories.insert(id);
                        }
                    }
                }
                // Verified histories already have their own files. A page cannot replace
                // the root snapshot, which may have advanced while the request ran.
                self.manager_state.section_list_state.splice(
                    plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                        ..plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                    1,
                );
                false
            }
            plugin_manager::NativePluginManagerDelivery::DownloadProgress {
                ticket,
                received,
                total,
            } => {
                if let Some(task) = self.manager_state.preparation_mut(ticket) {
                    task.progress = Some((received, total));
                }
                false
            }
            plugin_manager::NativePluginManagerDelivery::Prepared { ticket, result } => {
                if let Some(index) = self
                    .manager_state
                    .install_queue
                    .iter()
                    .position(|r| r.preparation.as_ref().is_some_and(|p| p.ticket == ticket))
                {
                    match result {
                        Ok(package) => {
                            self.manager_state.install_queue[index]
                                .preparation
                                .as_mut()
                                .unwrap()
                                .ready = Some(package)
                        }
                        Err(reason) => {
                            let failed = self.manager_state.install_queue.remove(index).unwrap();
                            self.install_error(failed.expected_id, reason, i18n);
                        }
                    }
                }
                false
            }
            plugin_manager::NativePluginManagerDelivery::Install {
                expected_id,
                outcome,
            } => {
                self.manager_state.active_install = None;
                match outcome {
                    plugin_manager::NativePluginInstallOutcome::Installed(receipt) => {
                        let installed_id = receipt.result.manifest.id.clone();
                        self.manager_state.failed_install_ids.remove(&installed_id);
                        let message = i18n
                            .t("plugin.url_install_success")
                            .replace("{{name}}", &receipt.result.manifest.name);
                        Arc::make_mut(&mut self.registry).accept_install(receipt);
                        self.reconcile_registry(cx);
                        self.manager_state
                            .available_updates
                            .retain(|entry| entry.id != installed_id);
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Success(message);
                        true
                    }
                    plugin_manager::NativePluginInstallOutcome::Failed(reason) => {
                        self.install_error(expected_id, reason, i18n);
                        false
                    }
                }
            }
            plugin_manager::NativePluginManagerDelivery::LocalPackageInspected {
                source_name,
                result,
            } => {
                match result {
                    Ok((package_bytes, preview)) => {
                        let installed_version = self
                            .registry
                            .plugins()
                            .iter()
                            .find(|plugin| plugin.manifest.id == preview.manifest.id)
                            .map(|plugin| plugin.manifest.version.clone());
                        self.manager_state.pending_local_install =
                            Some(plugin_manager::NativePluginPendingLocalInstall {
                                source_name,
                                package_bytes,
                                preview,
                                installed_version,
                            });
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Idle;
                    }
                    Err(error) => {
                        self.manager_state.pending_local_install = None;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.local_import_error")
                                    .replace("{{error}}", &error),
                            );
                    }
                }
                self.manager_state.section_list_state.splice(0..1, 1);
                false
            }
            plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled {
                plugin_id,
                result,
            } => {
                self.manager_state.active_install = None;
                match result {
                    Ok(installed) => {
                        let installed_id = installed.manifest.id.clone();
                        self.manager_state.failed_install_ids.remove(&installed_id);
                        let message = i18n
                            .t("plugin.url_install_success")
                            .replace("{{name}}", &installed.manifest.name);
                        self.replace_registry(
                            plugin_host::NativePluginRegistry::discover(settings_path),
                            cx,
                        );
                        self.manager_state
                            .available_updates
                            .retain(|entry| entry.id != installed_id);
                        self.manager_state.pending_local_install = None;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Success(message);
                        self.manager_state.section_list_state.splice(0..1, 1);
                        true
                    }
                    Err(error) => {
                        self.manager_state.failed_install_ids.insert(plugin_id);
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.local_import_error")
                                    .replace("{{error}}", &error),
                            );
                        self.manager_state.section_list_state.splice(0..1, 1);
                        false
                    }
                }
            }
            plugin_manager::NativePluginManagerDelivery::PreviewMarketplace(registry) => {
                let initial = std::mem::take(&mut self.compatibility_refresh_pending);
                self.manager_state.invalidate_marketplace();
                self.manager_state.history_page_ids.clear();
                self.manager_state.marketplace_entries = registry.plugins;
                self.manager_state.catalog_preview = true;
                self.manager_state.marketplace_load_state =
                    plugin_manager::NativePluginMarketplaceLoadState::Loaded;
                self.manager_state.operation_status =
                    plugin_manager::NativePluginManagerOperationStatus::Error(
                        i18n.t("plugin.catalog_read_only"),
                    );
                self.manager_state.section_list_state.splice(
                    plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                        ..plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                    1,
                );
                if initial {
                    self.reconcile_registry(cx);
                }
                initial
            }
            plugin_manager::NativePluginManagerDelivery::LoadMarketplace(result) => {
                let initial_refresh = std::mem::take(&mut self.compatibility_refresh_pending);
                match result {
                    Some(registry) => {
                        self.manager_state.invalidate_marketplace();
                        self.manager_state.catalog_preview = false;
                        self.manager_state.history_page_ids.clear();
                        self.manager_state.pending_histories.clear();
                        self.manager_state.failed_histories.clear();
                        if let Some(token) = self.catalog_history_cancellation.take() {
                            token.cancel();
                        }
                        {
                            let changed = self.registry_mut().refresh_catalog(&registry);
                            if changed
                                .iter()
                                .any(|id| id == oxideterm_ssh::SECURITY_KEY_PLUGIN_ID)
                            {
                                self.retire_security_key(None);
                            }
                        }
                        let installed = self
                            .registry
                            .plugins()
                            .iter()
                            .map(|plugin| plugin_host::NativePluginInstalledInfo {
                                id: plugin.manifest.id.clone(),
                                version: plugin.manifest.version.clone(),
                            })
                            .collect::<Vec<_>>();
                        self.manager_state.available_updates =
                            plugin_host::NativePluginRegistry::check_plugin_updates(
                                &registry, &installed,
                            );
                        // Discovery already retained language hints, tags, and compatibility
                        // corrections. A tab opened mid-refresh needs the full result now.
                        if initial_refresh
                            && self.manager_state.active_tab
                                != plugin_manager::NativePluginManagerTab::Marketplace
                        {
                            self.manager_state.marketplace_load_state =
                                plugin_manager::NativePluginMarketplaceLoadState::Cached;
                        } else {
                            self.manager_state.marketplace_entries = registry.plugins;
                            self.manager_state.marketplace_load_state =
                                plugin_manager::NativePluginMarketplaceLoadState::Loaded;
                        }
                        if initial_refresh {
                            self.reconcile_registry(cx);
                        } else {
                            self.sync_language_plugins(cx);
                            self.sync_remote_agent_plugins();
                        }
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Idle;
                    }
                    None => {
                        self.manager_state.marketplace_load_state =
                            plugin_manager::NativePluginMarketplaceLoadState::Failed;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.marketplace_load_error"),
                            );
                    }
                }
                self.manager_state.section_list_state.splice(
                    plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                        ..plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                    1,
                );
                initial_refresh
            }
            plugin_manager::NativePluginManagerDelivery::CheckUpdates(result) => {
                match result {
                    Some(updates) => {
                        let update_count = updates.len();
                        self.manager_state.available_updates = updates;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Success(format!(
                                "{update_count} {}",
                                i18n.t("plugin.updates")
                            ));
                    }
                    None => {
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.registry_error"),
                            );
                    }
                }
                false
            }
        }
    }
}
