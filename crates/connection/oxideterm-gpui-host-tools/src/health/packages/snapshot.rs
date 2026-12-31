use super::*;

impl HostPackageSnapshotDelivery {
    pub(crate) fn prepare(
        self,
        details: &mut crate::health::snapshot::SnapshotDetails,
    ) -> PreparedPackages {
        let Self {
            request,
            mut result,
        } = self;
        details.verify_inventory(&mut result, "PACKAGES", "__OXIDE_PACKAGE_ERROR__");
        let snapshot = result.ok().and_then(|mut output| {
            let mut parsed = (output.exit_code.unwrap_or(0) == 0)
                .then(|| parse_package_snapshot(&output.stdout));
            zeroize_host_snapshot_output(&mut output);
            // Partial results (e.g. a failed Homebrew cask query) retain their
            // valid entries, but the original error may quote raw host output.
            if let Some(ResourcePackageSnapshot {
                status: ResourcePackageStatus::Error { message },
                ..
            }) = &mut parsed
            {
                details
                    .record_warning(std::mem::replace(message, request.failure_fallback.clone()));
            }
            parsed
        });
        PreparedPackages { request, snapshot }
    }
}

impl HostToolsEntity {
    pub(in crate::health) fn package_snapshot_for(
        &self,
        connection_id: &str,
    ) -> Option<Arc<ResourcePackageSnapshot>> {
        self.host_packages
            .snapshot
            .as_ref()
            .filter(|_| self.host_packages.snapshot_connection_id.as_deref() == Some(connection_id))
            .cloned()
    }

    pub(in crate::health) fn package_snapshot_in_flight(&self) -> bool {
        self.host_packages.snapshot_in_flight
    }

    pub(crate) fn package_filter(&self) -> PackageFilter {
        self.host_packages.filter
    }

    pub(in crate::health) fn package_list_state(&self) -> ListState {
        self.host_packages.list_state.clone()
    }

    pub(crate) fn package_expanded_index(&self) -> Option<usize> {
        self.host_packages.expanded_index
    }

    pub(crate) fn select_package_filter(
        &mut self,
        filter: PackageFilter,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.host_packages.filter == filter {
            return false;
        }
        self.host_packages.filter = filter;
        self.host_packages.expanded_index = None;
        cx.notify();
        true
    }

    pub(crate) fn toggle_package_expanded(&mut self, index: usize, cx: &mut Context<Self>) {
        self.host_packages.expanded_index =
            (self.host_packages.expanded_index != Some(index)).then_some(index);
        cx.notify();
    }

    pub(in crate::health) fn sync_package_list_signatures(
        &self,
        identity: &str,
        signatures: &[u64],
    ) {
        sync_tauri_variable_list_state_by_signatures(
            &self.host_packages.list_state,
            &mut self.host_packages.list_cache.borrow_mut(),
            identity,
            signatures,
            TauriVirtualListSpec::new(px(HOST_PACKAGE_LIST_ESTIMATED_ROW_HEIGHT), 8),
        );
    }

    pub(in crate::health) fn package_inspect_command(
        &self,
        connection_id: &str,
        manager: &str,
        package_name: &str,
    ) -> Result<String, String> {
        let os_type = self
            .connection_os_type(connection_id)
            .unwrap_or_else(|| "Unknown".to_string());
        build_package_inspect_command(&os_type, manager, package_name)
            .map(|command| command.command)
    }

    pub(crate) fn request_package_snapshot(
        &mut self,
        connection_id: String,
        feedback: HostSnapshotFeedback,
        monitoring_enabled: bool,
        runtime: HostToolsRuntime,
        failure_fallback: String,
        cx: &mut Context<Self>,
    ) -> Vec<HostToolsNotice> {
        if !monitoring_enabled {
            return Vec::new();
        }
        if self.host_packages.snapshot_in_flight {
            return feedback.rejected(HostToolsNotice::SnapshotAlreadyRunning);
        }
        let Some(os_type) = self.connection_os_type(&connection_id) else {
            return feedback.rejected(HostToolsNotice::PackageConnectionMissing);
        };
        let command = build_package_snapshot_command(&os_type);
        let request = HostPackageSnapshotRequest {
            connection_id: connection_id.clone(),
            feedback,
            failure_fallback,
        };
        self.host_packages.running = Some(request.clone());
        self.host_packages.snapshot_in_flight = true;
        // Package inventory is read-only manual work, not a periodic sampler.
        let spawned = self.spawn_package_snapshot_capture(
            command.command,
            request,
            HOST_PACKAGE_SNAPSHOT_TIMEOUT,
            HOST_PACKAGE_SNAPSHOT_MAX_OUTPUT_SIZE,
            runtime,
        );
        if !spawned {
            self.host_packages.snapshot_in_flight = false;
            self.host_packages.running = None;
            return feedback.rejected(HostToolsNotice::PackageConnectionMissing);
        }
        cx.notify();
        Vec::new()
    }

    pub(crate) fn finish_host_packages_snapshot(
        &mut self,
        mut delivery: PreparedPackages,
        mut details: crate::health::snapshot::SnapshotDetails,
        cx: &mut Context<Self>,
    ) {
        if self.host_packages.running.as_ref() != Some(&delivery.request) {
            return;
        }
        let request = &mut delivery.request;
        self.host_packages.snapshot_in_flight = false;
        self.host_packages.running = None;
        let snapshot = delivery
            .snapshot
            .take()
            .unwrap_or_else(|| ResourcePackageSnapshot {
                status: ResourcePackageStatus::Error {
                    message: std::mem::take(&mut request.failure_fallback),
                },
                ..Default::default()
            });
        let failed = matches!(
            snapshot.status,
            ResourcePackageStatus::Error { .. } | ResourcePackageStatus::Unknown
        );
        if failed {
            details.unrecognized();
        } else {
            self.failure_expanded = false;
        }
        self.host_packages.details.replace(details, failed);
        if request.feedback.should_toast()
            && matches!(snapshot.status, ResourcePackageStatus::Available { .. })
        {
            cx.emit(HostToolsEvent::ShowNotice(
                HostToolsNotice::PackageSnapshotLoaded {
                    count: snapshot.entries.len(),
                },
            ));
        }
        self.host_packages.snapshot_connection_id =
            Some(std::mem::take(&mut request.connection_id));
        self.host_packages.snapshot = Some(Arc::new(snapshot));
        // A manager filter only exists while the host reports that manager;
        // otherwise the list would be empty with no chip to switch back.
        let filter_manager = package_filter_manager(self.host_packages.filter);
        let manager_present = filter_manager.is_some_and(|manager| {
            self.host_packages
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.managers.iter().any(|entry| entry.name == manager))
        });
        if filter_manager.is_some() && !manager_present {
            self.host_packages.filter = PackageFilter::All;
            self.host_packages.expanded_index = None;
        }
        cx.notify();
    }
}
