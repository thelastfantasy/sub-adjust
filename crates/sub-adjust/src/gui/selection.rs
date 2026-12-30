//! 文件列表的勾选与展开状态（不依赖界面，便于测试）。
//!
//! 树形模式下按目录分组：文件夹的勾选状态由其下所有文件（含更深层）决定，
//! 勾选 / 取消文件夹会同时作用于其下所有文件。扁平模式用于用户自行挑选的文件。

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::jobs;

/// 重启后恢复用的勾选状态。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionState {
    pub files: Vec<PathBuf>,
    pub checked: Vec<PathBuf>,
    pub expanded: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    All,
    Partial,
    None,
}

/// 渲染用的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Dir {
        path: PathBuf,
        name: String,
        depth: usize,
        check: Check,
        files: usize,
        expanded: bool,
    },
    File {
        path: PathBuf,
        name: String,
        depth: usize,
        checked: bool,
    },
}

#[derive(Debug, Default)]
pub struct FileSelection {
    /// 树形模式的根目录；`None` 为扁平模式。
    root: Option<PathBuf>,
    files: Vec<PathBuf>,
    checked: HashSet<PathBuf>,
    /// 已出现过的文件，用于区分"新文件"（按默认规则勾选）与"用户已调整过的文件"。
    seen: HashSet<PathBuf>,
    expanded: HashSet<PathBuf>,
}

impl FileSelection {
    /// 树形模式：根目录中的文件默认勾选，子目录中的文件默认不勾选，子目录默认折叠。
    pub fn tree(root: PathBuf) -> Self {
        Self {
            root: Some(root),
            ..Self::default()
        }
    }

    /// 扁平模式：所有文件默认勾选。
    pub fn flat() -> Self {
        Self::default()
    }

    /// 切换根目录，清除原有的勾选与展开状态。
    pub fn set_root(&mut self, root: PathBuf) {
        *self = Self::tree(root);
    }

    /// 更新文件列表。已有文件保持原来的勾选状态；新文件按默认规则勾选。
    pub fn set_files(&mut self, mut files: Vec<PathBuf>) {
        files.sort();
        files.dedup();
        let present: HashSet<&PathBuf> = files.iter().collect();
        self.checked.retain(|p| present.contains(p));
        self.seen.retain(|p| present.contains(p));
        for file in &files {
            if self.seen.insert(file.clone()) && self.default_checked(file) {
                self.checked.insert(file.clone());
            }
        }
        self.files = files;
    }

    /// 追加文件（去重），新文件按默认规则勾选。
    pub fn add(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        let mut all = self.files.clone();
        all.extend(files);
        self.set_files(all);
    }

    pub fn clear(&mut self) {
        let root = self.root.take();
        *self = Self {
            root,
            ..Self::default()
        };
    }

    fn default_checked(&self, file: &Path) -> bool {
        match &self.root {
            Some(root) => file.parent() == Some(root.as_path()),
            None => true,
        }
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn is_checked(&self, file: &Path) -> bool {
        self.checked.contains(file)
    }

    pub fn selected(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .filter(|f| self.checked.contains(*f))
            .cloned()
            .collect()
    }

    pub fn selected_count(&self) -> usize {
        self.checked.len()
    }

    pub fn toggle_file(&mut self, file: &Path) {
        if !self.checked.remove(file) && self.files.iter().any(|f| f == file) {
            self.checked.insert(file.to_path_buf());
        }
    }

    /// 文件夹全选时全部取消，否则全部勾选（含更深层的文件）。
    pub fn toggle_dir(&mut self, dir: &Path) {
        let check = self.dir_check(dir) != Check::All;
        for file in self.files.iter().filter(|f| f.starts_with(dir)) {
            if check {
                self.checked.insert(file.clone());
            } else {
                self.checked.remove(file);
            }
        }
    }

    pub fn set_all(&mut self, checked: bool) {
        self.checked = if checked {
            self.files.iter().cloned().collect()
        } else {
            HashSet::new()
        };
    }

    /// 整体的勾选状态。
    pub fn check(&self) -> Check {
        check_of(self.checked.len(), self.files.len())
    }

    /// 文件夹（含更深层）的勾选状态。
    pub fn dir_check(&self, dir: &Path) -> Check {
        let under: Vec<&PathBuf> = self.files.iter().filter(|f| f.starts_with(dir)).collect();
        check_of(under.iter().filter(|f| self.checked.contains(**f)).count(), under.len())
    }

    pub fn state(&self) -> SelectionState {
        let mut expanded: Vec<PathBuf> = self.expanded.iter().cloned().collect();
        expanded.sort();
        SelectionState {
            files: self.files.clone(),
            checked: self.selected(),
            expanded,
        }
    }

    /// 恢复勾选与展开状态。树形模式下文件列表以重新扫描的结果为准：
    /// 保存时已有的文件恢复当时的勾选，新出现的文件按默认规则；扁平模式恢复原来的文件列表。
    pub fn restore(&mut self, state: &SelectionState) {
        if self.root.is_none() {
            self.set_files(state.files.clone());
        }
        let known: HashSet<&PathBuf> = state.files.iter().collect();
        let checked: HashSet<&PathBuf> = state.checked.iter().collect();
        for file in &self.files {
            if known.contains(file) {
                if checked.contains(file) {
                    self.checked.insert(file.clone());
                } else {
                    self.checked.remove(file);
                }
            }
        }
        self.expanded = state.expanded.iter().cloned().collect();
    }

    pub fn toggle_expanded(&mut self, dir: &Path) {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
        }
    }

    /// 当前可见的行：每层先列文件夹、再列文件，均按名称排序；折叠的文件夹不列出其内容。
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        match &self.root {
            None => {
                for file in &self.files {
                    rows.push(Row::File {
                        path: file.clone(),
                        name: jobs::display_name(file),
                        depth: 0,
                        checked: self.is_checked(file),
                    });
                }
            }
            Some(root) => self.push_dir_rows(root, 0, &mut rows),
        }
        rows
    }

    fn push_dir_rows(&self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        // 直接子目录：取 dir 下各文件路径的第一层
        let subdirs: BTreeSet<PathBuf> = self
            .files
            .iter()
            .filter_map(|f| {
                let rel = f.strip_prefix(dir).ok()?;
                let mut parts = rel.components();
                let first = parts.next()?;
                parts.next().map(|_| dir.join(first))
            })
            .collect();
        for sub in subdirs {
            let expanded = self.expanded.contains(&sub);
            rows.push(Row::Dir {
                name: jobs::display_name(&sub),
                depth,
                check: self.dir_check(&sub),
                files: self.files.iter().filter(|f| f.starts_with(&sub)).count(),
                expanded,
                path: sub.clone(),
            });
            if expanded {
                self.push_dir_rows(&sub, depth + 1, rows);
            }
        }
        for file in self.files.iter().filter(|f| f.parent() == Some(dir)) {
            rows.push(Row::File {
                path: file.clone(),
                name: jobs::display_name(file),
                depth,
                checked: self.is_checked(file),
            });
        }
    }
}

fn check_of(checked: usize, total: usize) -> Check {
    match checked {
        0 => Check::None,
        n if n == total => Check::All,
        _ => Check::Partial,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from("/r").join(s)
    }

    fn sample() -> FileSelection {
        let mut sel = FileSelection::tree(PathBuf::from("/r"));
        sel.set_files(vec![
            p("b.srt"),
            p("a.ass"),
            p("S1/x.srt"),
            p("S1/y.srt"),
            p("S1/deep/z.ass"),
            p("SP/sp.srt"),
        ]);
        sel
    }

    fn row_names(sel: &FileSelection) -> Vec<String> {
        sel.rows()
            .iter()
            .map(|r| match r {
                Row::Dir { name, depth, .. } => format!("{}{name}/", "  ".repeat(*depth)),
                Row::File { name, depth, .. } => format!("{}{name}", "  ".repeat(*depth)),
            })
            .collect()
    }

    #[test]
    fn defaults_root_checked_subdirs_unchecked_and_collapsed() {
        let sel = sample();
        assert_eq!(sel.selected(), [p("a.ass"), p("b.srt")]);
        assert_eq!(sel.check(), Check::Partial);
        assert_eq!(sel.dir_check(&p("S1")), Check::None);
        assert_eq!(row_names(&sel), ["S1/", "SP/", "a.ass", "b.srt"]);
    }

    #[test]
    fn expand_shows_nested_rows() {
        let mut sel = sample();
        sel.toggle_expanded(&p("S1"));
        assert_eq!(
            row_names(&sel),
            ["S1/", "  deep/", "  x.srt", "  y.srt", "SP/", "a.ass", "b.srt"]
        );
        sel.toggle_expanded(&p("S1/deep"));
        assert_eq!(row_names(&sel)[2], "    z.ass");
        sel.toggle_expanded(&p("S1"));
        assert_eq!(
            row_names(&sel),
            ["S1/", "SP/", "a.ass", "b.srt"],
            "折叠后不列出内容，展开状态保留在子目录"
        );
        match &sel.rows()[0] {
            Row::Dir { files, .. } => assert_eq!(*files, 3, "文件数包含更深层"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn toggling_dir_affects_all_descendants() {
        let mut sel = sample();
        sel.toggle_dir(&p("S1"));
        assert_eq!(sel.dir_check(&p("S1")), Check::All);
        assert!(sel.is_checked(&p("S1/deep/z.ass")));
        // 文件夹内单独取消一个文件 → 文件夹半选
        sel.toggle_file(&p("S1/x.srt"));
        assert_eq!(sel.dir_check(&p("S1")), Check::Partial);
        assert_eq!(sel.dir_check(&p("S1/deep")), Check::All);
        // 半选时点文件夹 → 全选
        sel.toggle_dir(&p("S1"));
        assert_eq!(sel.dir_check(&p("S1")), Check::All);
        // 全选时点文件夹 → 全部取消
        sel.toggle_dir(&p("S1"));
        assert_eq!(sel.dir_check(&p("S1")), Check::None);
        assert!(!sel.is_checked(&p("S1/deep/z.ass")));
    }

    #[test]
    fn select_all_and_none() {
        let mut sel = sample();
        sel.set_all(true);
        assert_eq!((sel.check(), sel.selected_count()), (Check::All, 6));
        sel.set_all(false);
        assert_eq!((sel.check(), sel.selected_count()), (Check::None, 0));
    }

    #[test]
    fn refresh_keeps_user_choices_and_applies_defaults_to_new_files() {
        let mut sel = sample();
        sel.toggle_file(&p("a.ass")); // 用户取消
        sel.toggle_dir(&p("SP")); // 用户勾选
        sel.toggle_expanded(&p("S1"));
        sel.set_files(vec![
            p("a.ass"),
            p("b.srt"),
            p("c.ass"),
            p("S1/x.srt"),
            p("SP/sp.srt"),
            p("SP/new.srt"),
        ]);
        assert!(!sel.is_checked(&p("a.ass")), "保持用户取消");
        assert!(sel.is_checked(&p("SP/sp.srt")), "保持用户勾选");
        assert!(sel.is_checked(&p("c.ass")), "根目录新文件默认勾选");
        assert!(!sel.is_checked(&p("SP/new.srt")), "子目录新文件默认不勾选");
        assert!(!sel.is_checked(&p("S1/y.srt")) && sel.len() == 6, "消失的文件移除");
        assert!(row_names(&sel).contains(&"  x.srt".to_owned()), "展开状态保留");
    }

    #[test]
    fn changing_root_resets_state() {
        let mut sel = sample();
        sel.set_all(true);
        sel.set_root(PathBuf::from("/other"));
        assert!(sel.is_empty() && sel.selected_count() == 0);
    }

    #[test]
    fn state_roundtrip_keeps_choices_and_defaults_new_files() {
        let mut sel = sample();
        sel.toggle_file(&p("a.ass"));
        sel.toggle_file(&p("S1/x.srt"));
        sel.toggle_expanded(&p("S1"));
        let state = sel.state();

        // 重启后重新扫描：多了一个根目录新文件
        let mut restored = FileSelection::tree(PathBuf::from("/r"));
        let mut files = state.files.clone();
        files.push(p("new.srt"));
        restored.set_files(files);
        restored.restore(&state);
        assert!(!restored.is_checked(&p("a.ass")), "保持取消");
        assert!(restored.is_checked(&p("S1/x.srt")), "保持勾选");
        assert!(restored.is_checked(&p("new.srt")), "新文件按默认规则");
        assert_eq!(restored.rows().len(), sel.rows().len() + 1, "展开状态恢复");

        let mut flat = FileSelection::flat();
        flat.add([PathBuf::from("/a/x.srt"), PathBuf::from("/b/y.ass")]);
        flat.toggle_file(Path::new("/a/x.srt"));
        let mut back = FileSelection::flat();
        back.restore(&flat.state());
        assert_eq!(back.state(), flat.state());
    }

    #[test]
    fn flat_mode() {
        let mut sel = FileSelection::flat();
        sel.add([PathBuf::from("/a/x.srt"), PathBuf::from("/b/y.ass")]);
        sel.add([PathBuf::from("/a/x.srt")]);
        assert_eq!(sel.len(), 2, "去重");
        assert_eq!(sel.check(), Check::All, "扁平模式默认全部勾选");
        assert_eq!(row_names(&sel), ["x.srt", "y.ass"]);
        sel.toggle_file(Path::new("/a/x.srt"));
        assert_eq!(sel.selected(), [PathBuf::from("/b/y.ass")]);
        sel.toggle_file(Path::new("/not/in/list.srt"));
        assert_eq!(sel.selected_count(), 1, "不在列表中的文件不会被勾选");
        sel.clear();
        assert!(sel.is_empty());
    }
}
