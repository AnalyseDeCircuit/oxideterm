//! Read-only, virtualized grids. Sorting is a request to the snapshot owner.
mod model;
mod selection;
mod state;
mod view;

pub use model::{
    DataGridAlign, DataGridCell, DataGridCellKind, DataGridColumn, DataGridEvent, DataGridSnapshot,
    DataGridSort, DataGridSortDirection,
};
pub use selection::{
    CellCoord, SelectionRange, extend_selection, format_selection_for_clipboard, move_focus,
    select_all,
};
pub use state::{ColumnResizeDrag, DataGridState};
pub use view::{DataGridLabels, DataGridView};

#[cfg(test)]
mod tests;
