pub mod diagram;
pub mod highlight;
pub mod markdown;

pub use diagram::{render_html_preview, render_mermaid_block, render_svg_preview};
#[cfg(test)]
use markdown::markdown_text;
pub use markdown::{CachedMarkdown, render_markdown_doc};

use std::collections::{HashMap, HashSet};
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, OpenOptions};
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use egui::{Color32, ColorImage};

use crate::git;
use crate::theme;

pub(super) const MAX_PREVIEW_BYTES: u64 = 10 * 1024 * 1024;
pub const LARGE_TEXT_PREVIEW_BYTES: usize = 64 * 1024;
pub const LARGE_TEXT_PREVIEW_LINES: usize = 1_500;
pub const MAX_EDITABLE_TEXT_BYTES: usize = 512 * 1024;
pub const MAX_EDITABLE_TEXT_LINES: usize = 8_000;
const ASYNC_LOAD_BYTES_THRESHOLD: u64 = 256 * 1024;
pub const MAX_FAST_PREVIEW_LINE_CHARS: usize = 1_200;

#[derive(Clone, Debug)]
pub struct FileTreeNode {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub collapsed: bool,
    pub loaded: bool,
    pub children: Vec<FileTreeNode>,
    pub git_status: Option<String>,
}

pub enum DocumentKind {
    Loading,
    Markdown,
    Html,
    Mermaid,
    Svg,
    Text,
    Image(ColorImage),
}

pub struct OpenDocument {
    pub path: PathBuf,
    pub name: String,
    pub content: String,
    pub saved_content: String,
    pub byte_len: usize,
    pub line_ranges: Vec<(usize, usize)>,
    pub kind: DocumentKind,
    pub markdown_preview: bool,
    pub fast_text_preview: bool,
    pub can_edit_text: bool,
    pub content_hash: u64,
    pub markdown_cache: Option<CachedMarkdown>,
    #[allow(dead_code)]
    pub git_status: Option<String>,
    pub texture: Option<egui::TextureHandle>,
    pub disk_modified: Option<SystemTime>,
    pub externally_modified: bool,
}

impl OpenDocument {
    pub fn is_dirty(&self) -> bool {
        if matches!(self.kind, DocumentKind::Image(_) | DocumentKind::Loading)
            || !self.can_edit_text
        {
            return false;
        }
        self.content != self.saved_content
    }

    pub fn line_count(&self) -> usize {
        self.line_ranges.len()
    }

    pub fn line_str(&self, line_idx: usize) -> &str {
        self.line_ranges
            .get(line_idx)
            .and_then(|&(start, end)| self.content.get(start..end))
            .unwrap_or("")
    }

    pub fn mark_content_modified(&mut self) {
        self.byte_len = self.content.len();
        self.content_hash = hash_str(&self.content);
        self.markdown_cache = None;
    }

    pub fn rebuild_line_index(&mut self) {
        self.byte_len = self.content.len();
        self.line_ranges = compute_line_ranges(&self.content);
    }

    pub fn save(&mut self) -> Result<(), String> {
        if matches!(self.kind, DocumentKind::Image(_) | DocumentKind::Loading)
            || !self.can_edit_text
        {
            return Ok(());
        }
        fs::write(&self.path, &self.content)
            .map_err(|error| format!("保存文件失败（{}）：{error}", self.name))?;
        self.saved_content = self.content.clone();
        self.rebuild_line_index();
        self.content_hash = hash_str(&self.content);
        self.disk_modified = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        self.externally_modified = false;
        Ok(())
    }

    pub fn reload_from_disk(
        &mut self,
        root_dir: &Path,
        git_status: &HashMap<String, String>,
    ) -> Result<(), String> {
        let mut reloaded = load_document(&self.path, root_dir, git_status)?;
        reloaded.markdown_preview = self.markdown_preview;
        if reloaded.can_edit_text {
            reloaded.fast_text_preview = self.fast_text_preview;
        }
        *self = reloaded;
        Ok(())
    }
}

pub fn compute_line_ranges(text: &str) -> Vec<(usize, usize)> {
    if text.is_empty() {
        return vec![(0, 0)];
    }
    let bytes = text.as_bytes();
    let mut ranges = Vec::with_capacity((bytes.len() / 48).clamp(16, 65_536));
    let mut start = 0usize;
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let end = if idx > start && bytes[idx - 1] == b'\r' {
                idx - 1
            } else {
                idx
            };
            ranges.push((start, end));
            start = idx + 1;
        }
    }
    if start <= bytes.len() {
        let end = if bytes.len() > start && bytes[bytes.len() - 1] == b'\r' {
            bytes.len() - 1
        } else {
            bytes.len()
        };
        if start < bytes.len() || ranges.is_empty() {
            ranges.push((start, end));
        }
    }
    ranges
}

pub fn format_byte_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

enum FileLoadEvent {
    Loaded {
        path: PathBuf,
        result: Result<OpenDocument, String>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct QuickOpenState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub focus_requested: bool,
    pub indexed_files: Vec<(String, PathBuf)>,
}

pub struct ProjectFilesCache {
    pub root_dir: PathBuf,
    pub nodes: Vec<FileTreeNode>,
    pub open_docs: Vec<OpenDocument>,
    pub active_doc: Option<PathBuf>,
    pub selected_path: Option<PathBuf>,
    pub pending_scroll_to_path: Option<PathBuf>,
    pub pending_scroll_line: Option<usize>,
    pub find_open: bool,
    pub find_query: String,
    pub find_current_match: usize,
    pub find_focus_requested: bool,
    pub quick_open: QuickOpenState,
    pub git_status: HashMap<String, String>,
    pub error: Option<String>,
    tx: mpsc::Sender<FileLoadEvent>,
    rx: mpsc::Receiver<FileLoadEvent>,
    loading_paths: HashSet<PathBuf>,
    last_disk_check: Instant,
}

impl ProjectFilesCache {
    pub fn load(root_dir: &Path) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut cache = Self {
            root_dir: root_dir.to_path_buf(),
            nodes: Vec::new(),
            open_docs: Vec::new(),
            active_doc: None,
            selected_path: None,
            pending_scroll_to_path: None,
            pending_scroll_line: None,
            find_open: false,
            find_query: String::new(),
            find_current_match: 0,
            find_focus_requested: false,
            quick_open: QuickOpenState::default(),
            git_status: HashMap::new(),
            error: None,
            tx,
            rx,
            loading_paths: HashSet::new(),
            last_disk_check: Instant::now(),
        };
        cache.refresh();
        if let Some(first_md) = cache.find_initial_doc() {
            cache.open_file(&first_md);
        }
        cache
    }

    pub fn open_quick_open(&mut self) {
        self.quick_open.open = true;
        self.quick_open.query.clear();
        self.quick_open.selected_idx = 0;
        self.quick_open.focus_requested = true;
        self.quick_open.indexed_files = collect_project_files(&self.root_dir, 4_000);
    }

    pub fn check_active_doc_external_changes(&mut self) {
        if self.last_disk_check.elapsed() < Duration::from_millis(1_500) {
            return;
        }
        self.last_disk_check = Instant::now();
        let Some(active_path) = self.active_doc.clone() else {
            return;
        };
        if self.loading_paths.contains(&active_path) {
            return;
        }
        let Ok(disk_mtime) = fs::metadata(&active_path).and_then(|m| m.modified()) else {
            return;
        };
        let root_dir = self.root_dir.clone();
        let git_status = self.git_status.clone();
        if let Some(doc) = self.open_docs.iter_mut().find(|d| d.path == active_path) {
            if matches!(doc.kind, DocumentKind::Loading) {
                return;
            }
            if doc.disk_modified != Some(disk_mtime) {
                if doc.is_dirty() {
                    doc.externally_modified = true;
                } else if let Err(err) = doc.reload_from_disk(&root_dir, &git_status) {
                    self.error = Some(err);
                }
            }
        }
    }

    pub fn is_loading(&self) -> bool {
        !self.loading_paths.is_empty()
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            changed = true;
            match event {
                FileLoadEvent::Loaded { path, result } => {
                    self.loading_paths.remove(&path);
                    match result {
                        Ok(doc) => {
                            if let Some(slot) = self.open_docs.iter_mut().find(|d| d.path == path) {
                                *slot = doc;
                            }
                            self.error = None;
                        }
                        Err(err) => {
                            self.open_docs
                                .retain(|d| !(d.path == path && matches!(d.kind, DocumentKind::Loading)));
                            if self.active_doc.as_ref() == Some(&path)
                                && !self.open_docs.iter().any(|d| d.path == path)
                            {
                                self.active_doc = self.open_docs.first().map(|d| d.path.clone());
                            }
                            self.error = Some(err);
                        }
                    }
                }
            }
        }
        changed
    }

    pub fn refresh(&mut self) {
        if let Ok(mut img_cache) = markdown::markdown_image_cache().lock() {
            img_cache.retain(|k, _| !k.starts_with("local::"));
        }
        let mut expanded = HashSet::new();
        fn collect_expanded(nodes: &[FileTreeNode], out: &mut HashSet<PathBuf>) {
            for node in nodes {
                if node.is_dir && !node.collapsed {
                    out.insert(node.path.clone());
                    collect_expanded(&node.children, out);
                }
            }
        }
        collect_expanded(&self.nodes, &mut expanded);

        self.git_status = git::working_tree_status(&self.root_dir);
        match load_tree_level(&self.root_dir, &self.root_dir, &self.git_status) {
            Ok(mut nodes) => {
                fn restore_expanded(
                    nodes: &mut [FileTreeNode],
                    expanded: &HashSet<PathBuf>,
                    root: &Path,
                    git_status: &HashMap<String, String>,
                ) {
                    for node in nodes {
                        if node.is_dir
                            && expanded.contains(&node.path)
                            && let Ok(mut children) = load_tree_level(&node.path, root, git_status)
                        {
                            restore_expanded(&mut children, expanded, root, git_status);
                            node.children = children;
                            node.loaded = true;
                            node.collapsed = false;
                        }
                    }
                }
                if !expanded.is_empty() {
                    restore_expanded(&mut nodes, &expanded, &self.root_dir, &self.git_status);
                }
                self.nodes = nodes;
                self.sync_open_doc_git_status();
                self.error = None;
            }
            Err(err) => {
                self.nodes.clear();
                self.error = Some(err);
            }
        }
    }

    fn sync_open_doc_git_status(&mut self) {
        for doc in &mut self.open_docs {
            let rel = doc
                .path
                .strip_prefix(&self.root_dir)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"));
            doc.git_status = rel.and_then(|r| self.git_status.get(&r).cloned());
        }
    }

    fn sync_git_status_badges(&mut self) {
        fn update_nodes(
            nodes: &mut [FileTreeNode],
            root: &Path,
            git_status: &HashMap<String, String>,
        ) {
            for node in nodes {
                let rel = node
                    .path
                    .strip_prefix(root)
                    .ok()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                node.git_status = rel.and_then(|r| git_status.get(&r).cloned());
                if node.is_dir && !node.children.is_empty() {
                    update_nodes(&mut node.children, root, git_status);
                }
            }
        }
        update_nodes(&mut self.nodes, &self.root_dir, &self.git_status);
        self.sync_open_doc_git_status();
    }

    pub fn collapse_all(&mut self) {
        fn collapse_recursive(nodes: &mut [FileTreeNode]) {
            for node in nodes {
                if node.is_dir {
                    node.collapsed = true;
                    collapse_recursive(&mut node.children);
                }
            }
        }
        collapse_recursive(&mut self.nodes);
    }

    pub fn locate_active_file(&mut self) -> bool {
        let Some(target) = self.active_doc.clone() else {
            return false;
        };
        self.locate_file(&target)
    }

    pub fn locate_file(&mut self, target: &Path) -> bool {
        let root = self.root_dir.clone();
        let status = self.git_status.clone();
        let mut error = None;

        fn expand_to_target(
            nodes: &mut [FileTreeNode],
            target: &Path,
            root: &Path,
            status: &HashMap<String, String>,
            error: &mut Option<String>,
        ) -> bool {
            for node in nodes {
                if node.path == target {
                    return true;
                }
                if node.is_dir && target.starts_with(&node.path) {
                    node.collapsed = false;
                    if !node.loaded {
                        match load_tree_level(&node.path, root, status) {
                            Ok(children) => {
                                node.children = children;
                                node.loaded = true;
                            }
                            Err(err) => {
                                *error = Some(err);
                                return false;
                            }
                        }
                    }
                    return expand_to_target(&mut node.children, target, root, status, error);
                }
            }
            false
        }

        let found = expand_to_target(&mut self.nodes, target, &root, &status, &mut error);
        if let Some(err) = error {
            self.error = Some(err);
        }
        if found {
            self.selected_path = Some(target.to_path_buf());
            self.pending_scroll_to_path = Some(target.to_path_buf());
        }
        found
    }

    pub fn toggle_dir(&mut self, target: &Path) {
        let root = self.root_dir.clone();
        let status = self.git_status.clone();
        let mut error = None;
        fn walk(
            nodes: &mut [FileTreeNode],
            target: &Path,
            root: &Path,
            status: &HashMap<String, String>,
            error: &mut Option<String>,
        ) -> bool {
            for node in nodes {
                if node.path == target && node.is_dir {
                    node.collapsed = !node.collapsed;
                    if !node.collapsed && !node.loaded {
                        match load_tree_level(&node.path, root, status) {
                            Ok(children) => {
                                node.children = children;
                                node.loaded = true;
                            }
                            Err(err) => *error = Some(err),
                        }
                    }
                    return true;
                }
                if node.is_dir && walk(&mut node.children, target, root, status, error) {
                    return true;
                }
            }
            false
        }
        walk(&mut self.nodes, target, &root, &status, &mut error);
        if let Some(err) = error {
            self.error = Some(err);
        }
    }

    pub fn open_file(&mut self, path: &Path) {
        self.selected_path = Some(path.to_path_buf());
        if self.open_docs.iter().any(|doc| doc.path == path) {
            self.active_doc = Some(path.to_path_buf());
            self.error = None;
            return;
        }
        let metadata = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(error) => {
                self.error = Some(format!("读取文件属性失败：{error}"));
                return;
            }
        };
        if metadata.len() > MAX_PREVIEW_BYTES {
            self.error = Some("仅支持打开不超过 10 MiB 的文件".to_string());
            return;
        }

        if is_image(path) || metadata.len() > ASYNC_LOAD_BYTES_THRESHOLD {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let doc_path = path.to_path_buf();
            self.open_docs.push(OpenDocument {
                path: doc_path.clone(),
                name,
                content: String::new(),
                saved_content: String::new(),
                byte_len: metadata.len() as usize,
                line_ranges: Vec::new(),
                kind: DocumentKind::Loading,
                markdown_preview: false,
                fast_text_preview: false,
                can_edit_text: false,
                content_hash: 0,
                markdown_cache: None,
                git_status: None,
                texture: None,
                disk_modified: metadata.modified().ok(),
                externally_modified: false,
            });
            self.active_doc = Some(doc_path.clone());
            self.error = None;
            self.loading_paths.insert(doc_path.clone());

            let tx = self.tx.clone();
            let root_dir = self.root_dir.clone();
            let git_status = self.git_status.clone();
            std::thread::spawn(move || {
                let result = load_document(&doc_path, &root_dir, &git_status);
                let _ = tx.send(FileLoadEvent::Loaded {
                    path: doc_path,
                    result,
                });
            });
            return;
        }

        match load_document(path, &self.root_dir, &self.git_status) {
            Ok(doc) => {
                let doc_path = doc.path.clone();
                self.open_docs.push(doc);
                self.active_doc = Some(doc_path);
                self.error = None;
            }
            Err(err) => self.error = Some(err),
        }
    }

    pub fn close_doc(&mut self, path: &Path) {
        self.loading_paths.remove(path);
        self.open_docs.retain(|doc| doc.path != path);
        if self.active_doc.as_deref() == Some(path) {
            self.active_doc = self.open_docs.first().map(|d| d.path.clone());
        }
    }

    pub fn active_doc_mut(&mut self) -> Option<&mut OpenDocument> {
        let active = self.active_doc.as_ref()?;
        self.open_docs.iter_mut().find(|doc| &doc.path == active)
    }

    pub fn save_active_doc(&mut self) {
        let root_dir = self.root_dir.clone();
        if let Some(doc) = self.active_doc_mut() {
            match doc.save() {
                Ok(()) => {
                    self.error = None;
                    self.git_status = git::working_tree_status(&root_dir);
                    self.sync_git_status_badges();
                }
                Err(err) => self.error = Some(err),
            }
        }
    }

    fn find_initial_doc(&self) -> Option<PathBuf> {
        for node in &self.nodes {
            if !node.is_dir && node.name.eq_ignore_ascii_case("readme.md") {
                return Some(node.path.clone());
            }
        }
        for node in &self.nodes {
            if !node.is_dir && is_markdown(&node.path) {
                return Some(node.path.clone());
            }
        }
        None
    }
}

pub fn validate_new_file_relative_path(relative_path: &str) -> Result<PathBuf, String> {
    let clean = relative_path.trim();
    if clean.is_empty() || clean.ends_with('/') || clean.ends_with('\\') {
        return Err("请输入有效的相对文件路径".to_string());
    }

    let mut normalized = PathBuf::new();
    for component in Path::new(clean).components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err("仅允许在当前项目目录内创建相对路径文件".to_string());
            }
        }
    }

    if normalized.as_os_str().is_empty() {
        return Err("请输入有效的相对文件路径".to_string());
    }

    Ok(normalized)
}

pub fn create_new_file(root: &Path, relative_path: &str) -> Result<PathBuf, String> {
    let normalized = validate_new_file_relative_path(relative_path)?;
    let canonical_root =
        fs::canonicalize(root).map_err(|error| format!("解析项目根目录失败：{error}"))?;
    let canonical_target = canonical_root.join(&normalized);

    for ancestor in canonical_target.ancestors() {
        if ancestor.exists() {
            let resolved =
                fs::canonicalize(ancestor).map_err(|error| format!("校验路径失败：{error}"))?;
            if !resolved.starts_with(&canonical_root) {
                return Err("目标路径超出了项目根目录范围".to_string());
            }
            break;
        }
    }

    if let Some(parent) = canonical_target.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建父目录失败：{error}"))?;
        let resolved_parent =
            fs::canonicalize(parent).map_err(|error| format!("校验父目录失败：{error}"))?;
        if !resolved_parent.starts_with(&canonical_root) {
            return Err("目标路径超出了项目根目录范围".to_string());
        }
    }

    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&canonical_target)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "文件已存在，未覆盖".to_string()
            } else {
                format!("创建文件失败：{error}")
            }
        })?;

    Ok(root.join(&normalized))
}

/// Folds chains of single-child directories (e.g. `src/main/java/com/app`) into one compact node.
fn compact_single_child_dir(mut path: PathBuf, mut name: String) -> (PathBuf, String) {
    const MAX_COMPACT_DEPTH: usize = 16;
    for _ in 0..MAX_COMPACT_DEPTH {
        let Ok(entries) = fs::read_dir(&path) else {
            break;
        };
        let mut only_child: Option<(PathBuf, String)> = None;
        let mut stop = false;
        for entry in entries.flatten() {
            let child_name = entry.file_name().to_string_lossy().into_owned();
            if child_name == ".git" {
                continue;
            }
            if only_child.is_some() {
                stop = true;
                break;
            }
            // Only fold real directories (skip symlinks to avoid cycles)
            let is_real_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
            if !is_real_dir {
                stop = true;
                break;
            }
            only_child = Some((entry.path(), child_name));
        }
        if stop {
            break;
        }
        if let Some((child_path, child_name)) = only_child {
            path = child_path;
            name.push('/');
            name.push_str(&child_name);
        } else {
            break;
        }
    }
    (path, name)
}

pub fn load_tree_level(
    dir: &Path,
    root_dir: &Path,
    git_status: &HashMap<String, String>,
) -> Result<Vec<FileTreeNode>, String> {
    let entries = fs::read_dir(dir).map_err(|error| format!("读取目录失败：{error}"))?;
    let mut nodes = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("读取目录项失败：{error}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let is_dir = metadata.is_dir();
        let (path, name) = if is_dir {
            compact_single_child_dir(path, name)
        } else {
            (path, name)
        };
        let rel = path
            .strip_prefix(root_dir)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"));
        let status = rel.and_then(|r| git_status.get(&r).cloned());
        nodes.push(FileTreeNode {
            path,
            name,
            is_dir,
            collapsed: true,
            loaded: false,
            children: Vec::new(),
            git_status: status,
        });
    }
    nodes.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(nodes)
}

pub fn load_document(
    path: &Path,
    root_dir: &Path,
    git_status: &HashMap<String, String>,
) -> Result<OpenDocument, String> {
    let metadata = fs::metadata(path).map_err(|error| format!("读取文件属性失败：{error}"))?;
    if metadata.len() > MAX_PREVIEW_BYTES {
        return Err("仅支持打开不超过 10 MiB 的文件".to_string());
    }
    let bytes = fs::read(path).map_err(|error| format!("读取文件失败：{error}"))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let rel = path
        .strip_prefix(root_dir)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"));
    let status = rel.and_then(|r| git_status.get(&r).cloned());

    let disk_modified = fs::metadata(path).and_then(|m| m.modified()).ok();

    if is_image(path) {
        let image =
            image::load_from_memory(&bytes).map_err(|error| format!("解码图片失败：{error}"))?;
        let rgba = image.to_rgba8();
        return Ok(OpenDocument {
            path: path.to_path_buf(),
            name,
            content: String::new(),
            saved_content: String::new(),
            byte_len: bytes.len(),
            line_ranges: Vec::new(),
            kind: DocumentKind::Image(ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            )),
            markdown_preview: false,
            fast_text_preview: false,
            can_edit_text: false,
            content_hash: 0,
            markdown_cache: None,
            git_status: status,
            texture: None,
            disk_modified,
            externally_modified: false,
        });
    }
    if bytes.contains(&0) {
        return Err("暂不支持预览二进制文件".to_string());
    }
    let content =
        String::from_utf8(bytes).map_err(|_| "文件不是有效的 UTF-8 文本".to_string())?;
    let byte_len = content.len();
    let line_ranges = compute_line_ranges(&content);
    let line_count = line_ranges.len();
    let is_large_text =
        byte_len > LARGE_TEXT_PREVIEW_BYTES || line_count > LARGE_TEXT_PREVIEW_LINES;
    let can_edit_text =
        byte_len <= MAX_EDITABLE_TEXT_BYTES && line_count <= MAX_EDITABLE_TEXT_LINES;
    let content_hash = hash_str(&content);

    let md = is_markdown(path);
    let html = is_html(path);
    let mermaid = is_mermaid_file(path);
    let svg = is_svg(path);
    let markdown_cache = if md {
        Some(CachedMarkdown::parse(&content, content_hash))
    } else {
        None
    };
    let saved_content = if can_edit_text {
        content.clone()
    } else {
        String::new()
    };

    Ok(OpenDocument {
        path: path.to_path_buf(),
        name,
        saved_content,
        content,
        byte_len,
        line_ranges,
        kind: if md {
            DocumentKind::Markdown
        } else if html {
            DocumentKind::Html
        } else if mermaid {
            DocumentKind::Mermaid
        } else if svg {
            DocumentKind::Svg
        } else {
            DocumentKind::Text
        },
        markdown_preview: md || html || mermaid || svg,
        fast_text_preview: is_large_text,
        can_edit_text,
        content_hash,
        markdown_cache,
        git_status: status,
        texture: None,
        disk_modified,
        externally_modified: false,
    })
}

pub fn collect_project_files(root: &Path, limit: usize) -> Vec<(String, PathBuf)> {
    const SKIP_DIRS: &[&str] = &[
        ".git",
        "target",
        "node_modules",
        "build",
        "dist",
        ".gradle",
        ".idea",
        ".next",
        "__pycache__",
        ".venv",
    ];
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if ft.is_file()
                && let Ok(rel) = path.strip_prefix(root)
            {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                out.push((rel_str, path));
                if out.len() >= limit {
                    out.sort_by(|a, b| a.0.cmp(&b.0));
                    return out;
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Scores a relative path against a fuzzy query (higher is better; `None` if no match).
pub fn fuzzy_score_path(rel_path: &str, query: &str) -> Option<i32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let path_lower = rel_path.to_lowercase();
    let file_name = path_lower.rsplit('/').next().unwrap_or(&path_lower);

    // Exact or substring match gets a strong bonus
    if file_name == q {
        return Some(10_000);
    }
    if let Some(pos) = file_name.find(&q) {
        return Some(5_000 - pos as i32 * 10 - rel_path.len() as i32);
    }
    if let Some(pos) = path_lower.find(&q) {
        return Some(3_000 - pos as i32 * 5 - rel_path.len() as i32);
    }

    // Subsequence fuzzy match with consecutive & boundary bonuses
    let mut score = 0i32;
    let mut q_chars = q.chars().peekable();
    let mut prev_matched = false;
    let mut prev_ch = '/';
    for ch in path_lower.chars() {
        if let Some(&target) = q_chars.peek()
            && ch == target
        {
            q_chars.next();
            score += 20;
            if prev_matched {
                score += 15;
            }
            if matches!(prev_ch, '/' | '_' | '-' | '.') {
                score += 25;
            }
            prev_matched = true;
        } else {
            prev_matched = false;
        }
        prev_ch = ch;
    }
    if q_chars.peek().is_none() {
        Some(score - rel_path.len() as i32)
    } else {
        None
    }
}


pub(super) fn hash_str(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_lowercase().as_str(), "md" | "markdown"))
}

pub fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_lowercase().as_str(), "html" | "htm"))
}

pub fn is_mermaid_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_lowercase().as_str(), "mmd" | "mermaid"))
}

pub fn is_svg(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp"
            )
        })
}

pub fn file_badge_color(status: &str) -> Color32 {
    match status {
        "M" => theme::blue(),
        "A" | "U" => theme::green(),
        "D" => theme::red(),
        _ => theme::text_muted(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{load_document, markdown_text};

    #[test]
    fn renders_markdown_structure_as_readable_text() {
        let rendered = markdown_text("# Title\n\nA **bold** paragraph.\n\n- first\n- second");
        assert!(rendered.contains("# Title"));
        assert!(rendered.contains("A bold paragraph."));
        assert!(rendered.contains("• first"));
    }

    #[test]
    fn computes_balanced_column_widths_for_markdown_tables() {
        let table = super::markdown::MarkdownTable {
            alignments: vec![pulldown_cmark::Alignment::Left, pulldown_cmark::Alignment::Left],
            headers: vec!["项目".to_string(), "内容".to_string()],
            rows: vec![vec![
                "需求类型".to_string(),
                "公版 / 通用，含很长一段需要换行的需求范围说明文本".to_string(),
            ]],
        };
        let widths = super::markdown::compute_table_column_widths(&table, 600.0);
        assert_eq!(widths.len(), 2);
        assert!(widths[0] >= 84.0);
        assert!(widths[1] > widths[0]);
        assert!((widths[0] + widths[1] - 600.0).abs() < 1.0);
    }

    #[test]
    fn loads_edits_and_saves_document_to_disk() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let file = std::env::temp_dir().join(format!("fun-copilot-cli-doc-{unique}.md"));
        std::fs::write(&file, "# Hello").expect("initial write should succeed");

        let mut doc = load_document(&file, std::env::temp_dir().as_path(), &HashMap::new())
            .expect("document should load");
        assert!(!doc.is_dirty());
        assert!(doc.markdown_preview);

        doc.content.push_str("\nWorld");
        assert!(doc.is_dirty());
        doc.save().expect("save should succeed");
        assert!(!doc.is_dirty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Hello\nWorld");

        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn validates_new_file_relative_paths_and_blocks_escape_or_overwrite() {
        assert!(super::validate_new_file_relative_path("").is_err());
        assert!(super::validate_new_file_relative_path("/etc/passwd").is_err());
        assert!(super::validate_new_file_relative_path("../escape.txt").is_err());
        assert!(super::validate_new_file_relative_path("docs/../../escape.txt").is_err());
        assert!(super::validate_new_file_relative_path("docs/").is_err());
        assert!(super::validate_new_file_relative_path("docs/foo..bar.txt").is_ok());

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("fun-copilot-cli-newfile-{unique}"));
        std::fs::create_dir_all(&root).expect("temp root should be created");

        let created = super::create_new_file(&root, "nested/note.md").expect("create should work");
        assert!(created.exists());
        std::fs::write(&created, "keep me").expect("seed content");

        // Must never silently overwrite an existing file
        let err = super::create_new_file(&root, "nested/note.md").unwrap_err();
        assert!(err.contains("已存在"));
        assert_eq!(std::fs::read_to_string(&created).unwrap(), "keep me");

        // Refresh must preserve expanded directories
        let mut cache = super::ProjectFilesCache::load(&root);
        let nested_dir = root.join("nested");
        cache.toggle_dir(&nested_dir);
        assert!(cache.nodes.iter().any(|n| n.path == nested_dir && !n.collapsed));
        cache.refresh();
        let nested_node = cache
            .nodes
            .iter()
            .find(|n| n.path == nested_dir)
            .expect("nested dir should exist after refresh");
        assert!(!nested_node.collapsed);
        assert!(nested_node.loaded);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn renders_mermaid_state_diagram_with_chinese_labels_and_detects_html() {
        assert!(super::diagram::is_mermaid_block("mermaid", "graph TD\nA-->B"));
        assert!(super::diagram::is_mermaid_block("", "stateDiagram-v2\n[*] --> Idle"));
        assert!(!super::diagram::is_mermaid_block("rust", "fn main() {}"));

        let diagram = r#"stateDiagram-v2
    [*] --> Idle : 启动
    Idle --> TaskRunning : 收到任务
    state TaskRunning {
        [*] --> Executing
        Executing --> Waiting : 等待语音
    }
    TaskRunning --> Idle : 完成
"#;
        let (img, [w, h]) =
            super::diagram::rasterize_mermaid_diagram(diagram, crate::model::ThemeMode::Light)
                .expect("mermaid should rasterize");
        assert!(img.width() > 0 && img.height() > 0);
        assert!(w > 0.0 && h > 0.0);

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir();
        let html_file = temp_dir.join(format!("fun-copilot-cli-test-{unique}.html"));
        std::fs::write(&html_file, "<!doctype html><html><body><h1>Hi</h1></body></html>")
            .expect("html file should be written");
        assert!(super::is_html(&html_file));
        let empty_status = std::collections::HashMap::new();
        let doc = super::load_document(&html_file, &temp_dir, &empty_status)
            .expect("html doc should load");
        assert!(matches!(doc.kind, super::DocumentKind::Html));
        assert!(doc.markdown_preview);
        let _ = std::fs::remove_file(html_file);
    }

    #[test]
    fn renders_common_mermaid_diagrams_images_and_locates_opened_file() {
        // 1. Sequence, Class, Flowchart, Mindmap detection & rasterization
        let cases = [
            (
                "时序图",
                "sequenceDiagram\n    participant U as 用户\n    participant A as Agent\n    U->>A: 发起语音指令\n    A-->>U: 返回执行结果\n",
            ),
            (
                "类图",
                "classDiagram\n    class ChatSession {\n        +String id\n        +sendMessage()\n    }\n    class VoiceEngine {\n        +startAsr()\n    }\n    ChatSession --> VoiceEngine : 调用\n",
            ),
            (
                "流程图",
                "flowchart TD\n    A[唤醒词触发] --> B{是否有效?}\n    B -->|是| C[执行任务]\n    B -->|否| D[回到待机]\n",
            ),
            (
                "思维导图",
                "mindmap\n  root((HiSunmi 对话逻辑))\n    输入入口\n      文本输入\n      语音识别\n    会话管理\n      持久聊天\n      临时语音\n",
            ),
        ];

        for (expected_label, src) in cases {
            assert!(
                super::diagram::is_mermaid_block("", src),
                "untagged block should be detected for {expected_label}"
            );
            assert!(
                super::diagram::is_mermaid_block("text", src),
                "text-fenced block should be detected for {expected_label}"
            );
            assert_eq!(super::diagram::mermaid_diagram_label(src), expected_label);
            let (img, [w, h]) =
                super::diagram::rasterize_mermaid_diagram(src, crate::model::ThemeMode::Light)
                    .unwrap_or_else(|e| panic!("{expected_label} should rasterize: {e}"));
            assert!(img.width() > 0 && img.height() > 0, "{expected_label} image empty");
            assert!(w > 0.0 && h > 0.0, "{expected_label} logical size invalid");
        }
        assert!(!super::diagram::is_mermaid_block("text", "普通文本块，不是图表"));

        // 2. HTML <img> extraction & SVG/data-URI image decoding
        let imgs = super::markdown::extract_html_img_tags(
            r#"<p><img src="./assets/demo.svg" alt="架构图" width="400" /></p>"#,
        );
        assert_eq!(imgs, vec![("./assets/demo.svg".to_string(), "架构图".to_string())]);

        let svg_data_uri = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='64' height='32'><rect width='64' height='32' fill='%232f6fd6'/></svg>";
        let (img, [w, h]) = super::markdown::load_markdown_image_data(svg_data_uri, None)
            .expect("svg data URI should decode");
        assert!(img.width() > 0 && img.height() > 0);
        assert!((w - 64.0).abs() < 1.0 && (h - 32.0).abs() < 1.0);

        // 3. Locate opened file expands nested directories and queues scroll
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("fun-copilot-cli-locate-{unique}"));
        let deep_dir = root.join("docs").join("sub");
        std::fs::create_dir_all(&deep_dir).expect("nested dir should be created");
        let deep_file = deep_dir.join("flow.mmd");
        std::fs::write(&deep_file, "flowchart LR\nA-->B\n").expect("mmd file should write");

        let mut cache = super::ProjectFilesCache::load(&root);
        cache.open_file(&deep_file);
        assert!(matches!(
            cache.open_docs.last().unwrap().kind,
            super::DocumentKind::Mermaid
        ));
        cache.collapse_all();
        assert!(cache.locate_active_file());
        assert_eq!(cache.selected_path.as_deref(), Some(deep_file.as_path()));
        assert_eq!(
            cache.pending_scroll_to_path.as_deref(),
            Some(deep_file.as_path())
        );
        let docs_sub_node = cache
            .nodes
            .iter()
            .find(|n| n.name == "docs/sub")
            .expect("compacted docs/sub dir should exist");
        assert!(!docs_sub_node.collapsed);
        assert_eq!(docs_sub_node.path, deep_dir);
        assert!(docs_sub_node.children.iter().any(|c| c.path == deep_file));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn compacts_single_child_directories_and_keeps_branching_dirs_separate() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("fun-copilot-cli-compact-{unique}"));
        let chain_leaf = root.join("src").join("main").join("java").join("com").join("app");
        let empty_chain = root.join("empty_a").join("empty_b").join("empty_c");
        let branch_dir = root.join("mixed");
        std::fs::create_dir_all(&chain_leaf).unwrap();
        std::fs::create_dir_all(&empty_chain).unwrap();
        std::fs::create_dir_all(branch_dir.join("sub")).unwrap();
        std::fs::write(chain_leaf.join("Main.kt"), "fun main() {}").unwrap();
        std::fs::write(branch_dir.join("README.md"), "# Mixed").unwrap();

        let mut cache = super::ProjectFilesCache::load(&root);
        let chain_node = cache
            .nodes
            .iter()
            .find(|n| n.name == "src/main/java/com/app")
            .expect("single-child chain should compact");
        assert!(chain_node.collapsed);
        assert_eq!(chain_node.path, chain_leaf);

        let empty_node = cache
            .nodes
            .iter()
            .find(|n| n.name == "empty_a/empty_b/empty_c")
            .expect("multi-level empty dirs should compact");
        assert!(empty_node.collapsed);
        assert_eq!(empty_node.path, empty_chain);

        let mixed_node = cache
            .nodes
            .iter()
            .find(|n| n.name == "mixed")
            .expect("dir containing both file and subdir must not compact");
        assert_eq!(mixed_node.path, branch_dir);

        cache.toggle_dir(&chain_leaf);
        let expanded = cache
            .nodes
            .iter()
            .find(|n| n.path == chain_leaf)
            .unwrap();
        assert!(!expanded.collapsed);
        assert_eq!(expanded.children.len(), 1);
        assert_eq!(expanded.children[0].name, "Main.kt");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn large_files_use_virtualized_preview_cached_markdown_and_async_load() {
        let ranges = super::compute_line_ranges("first\r\nsecond\n\nlast");
        assert_eq!(ranges.len(), 4);
        assert_eq!(&"first\r\nsecond\n\nlast"[ranges[0].0..ranges[0].1], "first");
        assert_eq!(&"first\r\nsecond\n\nlast"[ranges[1].0..ranges[1].1], "second");
        assert_eq!(&"first\r\nsecond\n\nlast"[ranges[2].0..ranges[2].1], "");
        assert_eq!(&"first\r\nsecond\n\nlast"[ranges[3].0..ranges[3].1], "last");

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("fun-copilot-cli-large-{unique}"));
        std::fs::create_dir_all(&root).expect("temp dir should exist");

        // 1. Moderately large text file (> 64 KiB, < 512 KiB): fast preview on, still toggleable to edit
        let medium_file = root.join("medium.log");
        let medium_body = "2026-12-04 INFO sample log line for virtualized preview\n".repeat(1600);
        std::fs::write(&medium_file, &medium_body).expect("medium file write");
        let medium_doc = load_document(&medium_file, &root, &HashMap::new()).expect("load medium");
        assert!(medium_doc.fast_text_preview);
        assert!(medium_doc.can_edit_text);
        assert_eq!(medium_doc.line_count(), 1600);
        assert_eq!(
            medium_doc.line_str(0),
            "2026-12-04 INFO sample log line for virtualized preview"
        );

        // 2. Huge file (> 512 KiB): async load via ProjectFilesCache, read-only locked, no saved_content clone
        let huge_file = root.join("huge.md");
        let huge_body = "# Heading\n\nParagraph text for large markdown file performance.\n\n"
            .repeat(10_500);
        std::fs::write(&huge_file, &huge_body).expect("huge file write");
        let mut cache = super::ProjectFilesCache::load(&root);
        cache.open_file(&huge_file);
        assert!(cache.is_loading());
        assert!(matches!(
            cache.active_doc_mut().unwrap().kind,
            super::DocumentKind::Loading
        ));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while cache.is_loading() && std::time::Instant::now() < deadline {
            cache.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!cache.is_loading());
        let huge_doc = cache.active_doc_mut().expect("huge doc should be active");
        assert!(matches!(huge_doc.kind, super::DocumentKind::Markdown));
        assert!(huge_doc.fast_text_preview);
        assert!(!huge_doc.can_edit_text);
        assert!(huge_doc.saved_content.is_empty());
        assert!(huge_doc.markdown_cache.as_ref().unwrap().block_count() >= 21_000);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fuzzy_scores_and_ranks_project_paths() {
        let exact = super::fuzzy_score_path("src/ui/git_view.rs", "git_view").unwrap();
        let subseq = super::fuzzy_score_path("src/ui/git_view.rs", "gvrs").unwrap();
        assert!(exact > subseq);
        assert!(super::fuzzy_score_path("src/ui/git_view.rs", "zzzz").is_none());
        assert_eq!(super::fuzzy_score_path("Cargo.toml", ""), Some(0));
    }
}
