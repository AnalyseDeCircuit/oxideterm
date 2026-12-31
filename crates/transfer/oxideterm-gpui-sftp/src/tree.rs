use crate::file_list::FileOrder;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

use oxideterm_sftp::{
    SftpFileEntry, SftpFileType,
    browser_files::{SftpSortDirection, SftpSortField},
};

/// One flattened row of the sidebar remote tree.
#[derive(Clone, Debug)]
pub struct SftpTreeRow {
    pub entry: SftpFileEntry,
    pub depth: usize,
    pub expanded: bool,
    pub loading: bool,
}

#[derive(Default)]
pub(crate) struct TreeCache {
    rows: RefCell<Option<FlattenedTree>>,
    children: RefCell<HashMap<String, FileOrder>>,
}

struct FlattenedTree {
    root_order: Rc<Vec<usize>>,
    rows: Rc<Vec<TreeIndex>>,
    first_position: std::cell::OnceCell<HashMap<Box<str>, usize>>,
}

impl TreeCache {
    pub(crate) fn invalidate(&mut self, path: Option<&str>) {
        self.rows.get_mut().take();
        if let Some(path) = path {
            self.children.get_mut().remove(path);
        }
    }
}

pub(crate) struct TreeIndex {
    parent: Option<Rc<str>>,
    index: usize,
    pub depth: usize,
    pub expanded: bool,
    pub loading: bool,
}

pub struct SftpTreeData<'a> {
    pub(crate) order: &'a FileOrder,
    pub root: &'a [SftpFileEntry],
    pub tree_expanded: &'a HashSet<String>,
    pub tree_loading: &'a HashSet<String>,
    pub tree_pending: &'a VecDeque<String>,
    pub tree_children: &'a HashMap<String, Vec<SftpFileEntry>>,
    pub remote_sort_field: SftpSortField,
    pub remote_sort_direction: SftpSortDirection,
    pub remote_sort_case_sensitive: bool,
}

impl SftpTreeData<'_> {
    pub(crate) fn entry(&self, row: &TreeIndex) -> Option<&SftpFileEntry> {
        match row.parent.as_deref() {
            Some(parent) => self.tree_children.get(parent)?.get(row.index),
            None => self.root.get(row.index),
        }
    }

    pub(crate) fn position(&self, rows: &[TreeIndex], path: &str) -> Option<usize> {
        let cached = self.order.tree.rows.borrow();
        let tree = cached.as_ref()?;
        // Canonical paths may repeat through symlinks. Keep the first visible occurrence.
        tree.first_position
            .get_or_init(|| {
                let mut positions = HashMap::with_capacity(rows.len());
                for (index, row) in rows.iter().enumerate() {
                    if let Some(file) = self.entry(row) {
                        positions
                            .entry(Box::<str>::from(file.path.as_str()))
                            .or_insert(index);
                    }
                }
                positions
            })
            .get(path)
            .copied()
    }

    pub fn rows(&self) -> Vec<SftpTreeRow> {
        self.indices()
            .iter()
            .filter_map(|row| {
                Some(SftpTreeRow {
                    entry: self.entry(row)?.clone(),
                    depth: row.depth,
                    expanded: row.expanded,
                    loading: row.loading,
                })
            })
            .collect()
    }

    pub(crate) fn indices(&self) -> Rc<Vec<TreeIndex>> {
        let root_order = self.order.indices(
            self.root,
            "",
            self.remote_sort_field,
            self.remote_sort_direction,
            self.remote_sort_case_sensitive,
        );
        let mut cached = self.order.tree.rows.borrow_mut();
        if let Some(tree) = cached.as_ref()
            && Rc::ptr_eq(&tree.root_order, &root_order)
        {
            return tree.rows.clone();
        }
        let mut rows = Vec::new();
        let pending = self.tree_pending.iter().collect::<HashSet<_>>();
        self.append(
            None,
            self.root,
            &root_order,
            &mut HashSet::new(),
            &pending,
            &mut rows,
        );
        let rows = Rc::new(rows);
        *cached = Some(FlattenedTree {
            root_order,
            rows: rows.clone(),
            first_position: Default::default(),
        });
        rows
    }

    fn append(
        &self,
        parent: Option<Rc<str>>,
        files: &[SftpFileEntry],
        indices: &[usize],
        ancestors: &mut HashSet<Rc<str>>,
        pending: &HashSet<&String>,
        rows: &mut Vec<TreeIndex>,
    ) {
        for &index in indices {
            let entry = &files[index];
            // Only cut cycles on this branch; sibling links may share a target.
            if ancestors.contains(entry.path.as_str()) {
                continue;
            }
            let dir = entry.file_type == SftpFileType::Directory;
            let expanded = dir && self.tree_expanded.contains(&entry.path);
            rows.push(TreeIndex {
                parent: parent.clone(),
                index,
                depth: ancestors.len(),
                expanded,
                loading: dir
                    && (self.tree_loading.contains(&entry.path) || pending.contains(&entry.path)),
            });
            if expanded && let Some(children) = self.tree_children.get(&entry.path) {
                let path = Rc::<str>::from(entry.path.as_str());
                ancestors.insert(path.clone());
                let child_indices = self
                    .order
                    .tree
                    .children
                    .borrow_mut()
                    .entry(path.to_string())
                    .or_default()
                    .indices(
                        children,
                        "",
                        self.remote_sort_field,
                        self.remote_sort_direction,
                        self.remote_sort_case_sensitive,
                    );
                self.append(
                    Some(path.clone()),
                    children,
                    &child_indices,
                    ancestors,
                    pending,
                    rows,
                );
                ancestors.remove(&path);
            }
        }
    }
}
