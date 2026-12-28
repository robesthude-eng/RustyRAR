//! Rows of the file table: folder tree with inline expansion, search results and the row cache.

use rustyrar_core::ArchiveEntry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone)]
pub struct DisplayRow {
    pub display_name: String,
    pub full_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: Option<u64>,
    pub ratio: Option<f64>,
    pub modified: Option<String>,
    pub method: Option<String>,
    pub encrypted: bool,
    /// Indent level below the current folder.
    pub depth: usize,
}

impl DisplayRow {
    fn folder(name: &str, full_path: &str) -> Self {
        Self {
            display_name: name.to_owned(),
            full_path: full_path.to_owned(),
            is_dir: true,
            size: 0,
            compressed_size: None,
            ratio: None,
            modified: None,
            method: None,
            encrypted: false,
            depth: 0,
        }
    }

    fn entry(e: &ArchiveEntry, name: &str, full_path: &str) -> Self {
        Self {
            display_name: name.to_owned(),
            full_path: full_path.to_owned(),
            is_dir: e.is_dir,
            size: e.size,
            compressed_size: e.compressed_size,
            ratio: e.ratio,
            modified: e.modified.clone(),
            method: e.method.clone(),
            encrypted: e.encrypted,
            depth: 0,
        }
    }
}

pub fn normalize_archive_path(path: &str) -> String {
    path.replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Sort key inside one folder: folders first, then by name. The exact name and the
/// sequence number keep "Docs" and "docs" (or duplicate entries) apart.
type Key = (bool, String, String, usize);

fn key(is_file: bool, name: &str, seq: usize) -> Key {
    (is_file, name.to_lowercase(), name.to_owned(), seq)
}

/// Contents of `current_dir`, with the content of every `expanded` folder listed under it.
pub fn build_tree_view(
    entries: &[ArchiveEntry],
    current_dir: &str,
    expanded: &BTreeSet<String>,
) -> Vec<DisplayRow> {
    let mut children: HashMap<String, BTreeMap<Key, DisplayRow>> = HashMap::new();
    for (seq, e) in entries.iter().enumerate() {
        let norm = normalize_archive_path(&e.path);
        let rest = if current_dir.is_empty() {
            norm.as_str()
        } else {
            match norm
                .strip_prefix(current_dir)
                .and_then(|r| r.strip_prefix('/'))
            {
                Some(r) => r,
                None => continue,
            }
        };
        if rest.is_empty() {
            continue;
        }

        let mut parent = current_dir.to_owned();
        let mut parts = rest.split('/').peekable();
        while let Some(name) = parts.next() {
            let full = if parent.is_empty() {
                name.to_owned()
            } else {
                format!("{parent}/{name}")
            };
            let siblings = children.entry(parent).or_default();
            if parts.peek().is_some() {
                siblings
                    .entry(key(false, name, 0))
                    .or_insert_with(|| DisplayRow::folder(name, &full));
            } else if e.is_dir {
                siblings.insert(key(false, name, 0), DisplayRow::entry(e, name, &full));
            } else {
                siblings.insert(key(true, name, seq), DisplayRow::entry(e, name, &full));
            }
            parent = full;
        }
    }

    // Iterative walk, so a very deep archive cannot overflow the stack.
    let mut out = Vec::new();
    let mut stack: Vec<DisplayRow> = children
        .remove(current_dir)
        .map(|c| c.into_values().rev().collect())
        .unwrap_or_default();
    while let Some(row) = stack.pop() {
        if row.is_dir && expanded.contains(&row.full_path) {
            if let Some(kids) = children.remove(&row.full_path) {
                let depth = row.depth + 1;
                stack.extend(kids.into_values().rev().map(|mut k| {
                    k.depth = depth;
                    k
                }));
            }
        }
        out.push(row);
    }
    out
}

/// Rows to show: a flat search over the whole archive, or the folder tree.
pub fn build_rows(
    entries: &[ArchiveEntry],
    current_dir: &str,
    filter_lower: &str,
    expanded: &BTreeSet<String>,
) -> Vec<DisplayRow> {
    if filter_lower.is_empty() {
        return build_tree_view(entries, current_dir, expanded);
    }
    let mut out: Vec<DisplayRow> = entries
        .iter()
        .filter(|e| e.path.to_lowercase().contains(filter_lower))
        .map(|e| {
            let norm = normalize_archive_path(&e.path);
            DisplayRow::entry(e, &norm, &norm)
        })
        .collect();
    out.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
        })
    });
    out
}

/// Every folder in the archive, including folders that have no entry of their own.
pub fn all_folders(entries: &[ArchiveEntry]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for e in entries {
        let norm = normalize_archive_path(&e.path);
        if e.is_dir && !norm.is_empty() {
            out.insert(norm.clone());
        }
        for (i, _) in norm.match_indices('/') {
            out.insert(norm[..i].to_owned());
        }
    }
    out
}

/// Keeps the built rows until the folder, the filter or the tree changes.
#[derive(Default)]
pub struct RowCache {
    /// `None` means "not built yet". An empty key would look like the archive root.
    key: Option<(String, String)>,
    pub rows: Vec<DisplayRow>,
}

impl RowCache {
    pub fn invalidate(&mut self) {
        self.key = None;
        self.rows.clear();
    }

    pub fn refresh(
        &mut self,
        entries: &[ArchiveEntry],
        current_dir: &str,
        filter_lower: &str,
        expanded: &BTreeSet<String>,
    ) {
        let key = Some((current_dir.to_owned(), filter_lower.to_owned()));
        if self.key != key {
            self.rows = build_rows(entries, current_dir, filter_lower, expanded);
            self.key = key;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(path: &str, is_dir: bool) -> ArchiveEntry {
        ArchiveEntry {
            path: path.to_owned(),
            name: path.rsplit('/').next().unwrap_or(path).to_owned(),
            parent: path
                .rsplit_once('/')
                .map(|p| p.0.to_owned())
                .unwrap_or_default(),
            is_dir,
            size: 1,
            compressed_size: None,
            ratio: None,
            modified: None,
            encrypted: false,
            method: None,
            crc32: None,
        }
    }

    fn names(rows: &[DisplayRow]) -> Vec<(&str, usize)> {
        rows.iter()
            .map(|r| (r.display_name.as_str(), r.depth))
            .collect()
    }

    #[test]
    fn root_is_built_right_after_opening_and_reopening() {
        let mut cache = RowCache::default();
        let none = BTreeSet::new();
        cache.refresh(&[mk("a/b.txt", false)], "", "", &none);
        assert_eq!(names(&cache.rows), [("a", 0)]);
        cache.invalidate();
        cache.refresh(&[mk("z.txt", false)], "", "", &none);
        assert_eq!(names(&cache.rows), [("z.txt", 0)]);
    }

    #[test]
    fn expanded_folders_show_nested_files() {
        let entries = [
            mk("a/b/c.txt", false),
            mk("a/d.txt", false),
            mk("e.txt", false),
        ];
        let open = all_folders(&entries);
        assert_eq!(
            names(&build_tree_view(&entries, "", &open)),
            [("a", 0), ("b", 1), ("c.txt", 2), ("d.txt", 1), ("e.txt", 0)]
        );
        assert_eq!(
            names(&build_tree_view(&entries, "a", &BTreeSet::new())),
            [("b", 0), ("d.txt", 0)]
        );
    }

    #[test]
    fn folders_that_differ_only_in_case_stay_separate() {
        let entries = [mk("Docs/one.txt", false), mk("docs/two.txt", false)];
        let rows = build_tree_view(&entries, "", &all_folders(&entries));
        assert_eq!(
            names(&rows),
            [("Docs", 0), ("one.txt", 1), ("docs", 0), ("two.txt", 1)]
        );
    }
}
