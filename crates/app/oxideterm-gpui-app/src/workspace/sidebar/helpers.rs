use super::*;
pub(super) use oxideterm_gpui_shell::chrome::mix_rgb;

pub(in crate::workspace) fn active_session_readiness(
    readiness: &NodeReadiness,
) -> ActiveSessionReadiness {
    match readiness {
        NodeReadiness::Ready => ActiveSessionReadiness::Ready,
        NodeReadiness::Connecting => ActiveSessionReadiness::Connecting,
        NodeReadiness::Error => ActiveSessionReadiness::Error,
        NodeReadiness::Disconnected => ActiveSessionReadiness::Disconnected,
    }
}
