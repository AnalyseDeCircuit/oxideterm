//! Virtualized grids. Sorting and edits are requests to the snapshot owner.
mod model;
mod selection;
mod state;
mod view;

pub use model::{
    DataGridAlign, DataGridCell, DataGridCellKind, DataGridColumn, DataGridEvent, DataGridSnapshot,
    DataGridSort, DataGridSortDirection, DataGridSource,
};
pub use selection::{
    CellCoord, SelectionRange, append_tsv_field, extend_selection, format_selection_for_clipboard,
    move_focus, select_all,
};
pub use state::{ColumnResizeDrag, DataGridState};
pub use view::{DataGridLabels, DataGridView};

/// Native revisions are optional. Order requests across all grids in the app
/// even if the platform cannot report external clipboard replacements.
pub struct GridCopyTicket {
    revision: Option<u32>,
    request: std::sync::Arc<()>,
}

#[derive(Default)]
struct LatestCopy(std::sync::Arc<()>);
impl gpui::Global for LatestCopy {}

impl GridCopyTicket {
    pub fn begin(cx: &mut gpui::App) -> Self {
        let request = std::sync::Arc::new(());
        cx.default_global::<LatestCopy>().0 = request.clone();
        Self {
            revision: cx.clipboard_sequence_number(),
            request,
        }
    }

    pub fn current(&self, cx: &gpui::App) -> bool {
        cx.try_global::<LatestCopy>()
            .is_some_and(|latest| std::sync::Arc::ptr_eq(&latest.0, &self.request))
            && self.revision == cx.clipboard_sequence_number()
    }
}

#[cfg(test)]
mod tests;
