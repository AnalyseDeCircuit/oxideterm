use super::*;
use oxideterm_connection_monitor::container as model;

pub(crate) enum ContainerPayload {
    Discovery(model::ContainerDiscovery),
    Snapshot(model::ContainerSnapshot),
    Registries(Vec<model::ContainerRegistry>),
    Stats(Vec<ContainerStat>),
    Text(CapturedLines),
}

impl HostContainerCaptureDelivery {
    pub(crate) fn prepare(
        mut self,
        details: &mut crate::health::snapshot::SnapshotDetails,
    ) -> HostContainerCaptureDelivery<ContainerPayload> {
        use HostContainerCaptureKind as Kind;
        let section = match self.request.kind {
            Kind::Discovery => Some("CONTAINER_DISCOVER"),
            Kind::Snapshot(_) => Some("CONTAINER"),
            Kind::Stats => Some("CONTAINER_STATS"),
            Kind::Registries => Some("CONTAINER_REGISTRIES"),
            Kind::Text { .. } => None,
        };
        if let Some(section) = section {
            details.verify_inventory(&mut self.result, section, "");
        }
        let result = self.result.and_then(|mut output| {
            let success = output.exit_code.unwrap_or(0) == 0;
            let payload = match &self.request.kind {
                Kind::Discovery if container_action_succeeded(&output) => Some(
                    ContainerPayload::Discovery(model::parse_discovery(&output.stdout)),
                ),
                Kind::Snapshot(_) if success => Some(ContainerPayload::Snapshot(
                    model::parse_snapshot(&output.stdout),
                )),
                Kind::Stats if success => model::parse_stats(&output.stdout)
                    .ok()
                    .map(ContainerPayload::Stats),
                Kind::Registries if success => Some(ContainerPayload::Registries(
                    model::parse_registries(&output.stdout),
                )),
                Kind::Text { capture, .. } => {
                    let text = if container_capture_succeeded(&output) {
                        Some(std::mem::take(&mut output.stdout))
                    } else if matches!(capture, ContainerCapture::ManifestInspect { .. }) {
                        // Podman embeds a single-image manifest in its rejection of a non-list.
                        model::recover_single_image_manifest(&output.stderr)
                    } else {
                        None
                    };
                    text.map(|text| {
                        ContainerPayload::Text(CapturedLines::new(text, output.truncated))
                    })
                }
                _ => None,
            };
            zeroize_host_snapshot_output(&mut output);
            payload.ok_or(())
        });
        HostContainerCaptureDelivery {
            request: self.request,
            result,
        }
    }
}
