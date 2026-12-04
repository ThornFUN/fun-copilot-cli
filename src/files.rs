use std::collections::{HashMap, HashSet};
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, OpenOptions};
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{
    Color32, ColorImage, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, Stroke,
    TextureHandle, TextureOptions, Ui,
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::git;
use crate::model::ThemeMode;
use crate::theme;

const MAX_PREVIEW_BYTES: u64 = 10 * 1024 * 1024;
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

pub struct ProjectFilesCache {
    pub root_dir: PathBuf,
    pub nodes: Vec<FileTreeNode>,
    pub open_docs: Vec<OpenDocument>,
    pub active_doc: Option<PathBuf>,
    pub selected_path: Option<PathBuf>,
    pub pending_scroll_to_path: Option<PathBuf>,
    pub git_status: HashMap<String, String>,
    pub error: Option<String>,
    tx: mpsc::Sender<FileLoadEvent>,
    rx: mpsc::Receiver<FileLoadEvent>,
    loading_paths: HashSet<PathBuf>,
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
            git_status: HashMap::new(),
            error: None,
            tx,
            rx,
            loading_paths: HashSet::new(),
        };
        cache.refresh();
        if let Some(first_md) = cache.find_initial_doc() {
            cache.open_file(&first_md);
        }
        cache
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
        if let Ok(mut img_cache) = markdown_image_cache().lock() {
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
    })
}

#[derive(Clone, Debug, PartialEq)]
struct MarkdownTable {
    alignments: Vec<Alignment>,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

fn display_width_units(text: &str) -> usize {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum()
}

fn compute_table_column_widths(table: &MarkdownTable, available_width: f32) -> Vec<f32> {
    let col_count = table
        .headers
        .len()
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(1);

    let mut max_units = vec![4usize; col_count];
    for (idx, cell) in table.headers.iter().enumerate() {
        max_units[idx] = max_units[idx].max(display_width_units(cell.trim()));
    }
    for row in &table.rows {
        for (idx, cell) in row.iter().enumerate() {
            if idx < col_count {
                max_units[idx] = max_units[idx].max(display_width_units(cell.trim()));
            }
        }
    }

    // Cap per-column weight so one huge description column doesn't crush short ID/date columns
    let weights: Vec<f32> = max_units
        .iter()
        .map(|&units| (units.clamp(6, 48)) as f32)
        .collect();
    let total_weight: f32 = weights.iter().sum::<f32>().max(1.0);
    let min_col_width = 84.0_f32;
    let target_width = available_width.max(min_col_width * col_count as f32);

    let mut widths: Vec<f32> = weights
        .iter()
        .map(|&w| ((w / total_weight) * target_width).max(min_col_width))
        .collect();

    // Re-normalize to fit available_width when possible
    let sum: f32 = widths.iter().sum();
    if sum > target_width && target_width > min_col_width * col_count as f32 {
        let excess = sum - target_width;
        let shrinkable: f32 = widths.iter().map(|&w| (w - min_col_width).max(0.0)).sum();
        if shrinkable > 0.0 {
            for w in &mut widths {
                let can_shrink = (*w - min_col_width).max(0.0);
                *w -= excess * (can_shrink / shrinkable);
            }
        }
    }

    widths
}

fn render_markdown_table(ui: &mut Ui, table: &MarkdownTable) {
    let col_count = table
        .headers
        .len()
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return;
    }

    let available_width = ui.available_width().max(240.0);
    let col_widths = compute_table_column_widths(table, available_width);
    let total_width: f32 = col_widths.iter().sum();
    let cell_pad_x = 12.0_f32;
    let cell_pad_y = 8.0_f32;
    let header_font = FontId::proportional(13.0);
    let body_font = FontId::proportional(13.0);

    let render_inner = |ui: &mut Ui| {
        Frame::new()
            .fill(theme::bg_elevated())
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .stroke(Stroke::new(1.0, theme::border()))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

                let paint_row = |ui: &mut Ui,
                                 cells: &[String],
                                 is_header: bool,
                                 row_index: usize,
                                 has_bottom_border: bool| {
                    let mut galleys = Vec::with_capacity(col_count);
                    let mut row_height = 30.0_f32;

                    for (col_idx, &col_w) in col_widths.iter().enumerate() {
                        let text = cells
                            .get(col_idx)
                            .map(|s| s.trim())
                            .unwrap_or("");
                        let wrap_w = (col_w - cell_pad_x * 2.0).max(24.0);
                        let color = if is_header {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        };
                        let font = if is_header {
                            header_font.clone()
                        } else {
                            body_font.clone()
                        };
                        let galley = ui.painter().layout(text.to_string(), font, color, wrap_w);
                        row_height = row_height.max(galley.size().y + cell_pad_y * 2.0);
                        galleys.push(galley);
                    }

                    let (row_rect, _) = ui.allocate_exact_size(
                        egui::vec2(total_width, row_height),
                        egui::Sense::hover(),
                    );
                    let painter = ui.painter();
                    let row_bg = if is_header {
                        theme::bg_inset()
                    } else if row_index % 2 == 1 {
                        theme::bg_terminal()
                    } else {
                        theme::bg_elevated()
                    };
                    painter.rect_filled(row_rect, 0, row_bg);

                    let mut x = row_rect.left();
                    for (col_idx, galley) in galleys.into_iter().enumerate() {
                        let col_w = col_widths[col_idx];
                        let alignment = table
                            .alignments
                            .get(col_idx)
                            .copied()
                            .unwrap_or(Alignment::None);
                        let text_x = match alignment {
                            Alignment::Center => x + ((col_w - galley.size().x) * 0.5).max(cell_pad_x),
                            Alignment::Right => {
                                (x + col_w - cell_pad_x - galley.size().x).max(x + cell_pad_x)
                            }
                            Alignment::None | Alignment::Left => x + cell_pad_x,
                        };
                        let text_y = row_rect.top() + cell_pad_y;
                        let cell_clip = Rect::from_min_size(
                            Pos2::new(x, row_rect.top()),
                            egui::vec2(col_w, row_height),
                        );
                        let cell_painter = painter.with_clip_rect(cell_clip);
                        let pos = Pos2::new(text_x, text_y);
                        cell_painter.galley(pos, galley.clone(), Color32::TRANSPARENT);
                        if is_header {
                            // Subtle faux-semibold weight for table headers
                            cell_painter.galley(
                                Pos2::new(text_x + 0.35, text_y),
                                galley,
                                Color32::TRANSPARENT,
                            );
                        }

                        x += col_w;
                        if col_idx + 1 < col_count {
                            painter.vline(
                                x,
                                row_rect.y_range(),
                                Stroke::new(1.0, theme::border()),
                            );
                        }
                    }

                    if has_bottom_border {
                        let stroke_color = if is_header {
                            theme::border_strong()
                        } else {
                            theme::border()
                        };
                        painter.hline(
                            row_rect.x_range(),
                            row_rect.bottom(),
                            Stroke::new(1.0, stroke_color),
                        );
                    }
                };

                if !table.headers.is_empty() {
                    paint_row(ui, &table.headers, true, 0, !table.rows.is_empty());
                }
                for (row_idx, row) in table.rows.iter().enumerate() {
                    let has_bottom = row_idx + 1 < table.rows.len();
                    paint_row(ui, row, false, row_idx, has_bottom);
                }
            });
    };

    if total_width > available_width + 2.0 {
        egui::ScrollArea::horizontal()
            .id_salt(("md_table", ui.next_auto_id()))
            .show(ui, render_inner);
    } else {
        render_inner(ui);
    }
    ui.add_space(10.0);
}

fn markdown_options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

fn hash_str(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn first_mermaid_directive_line(code: &str) -> Option<&str> {
    let mut lines = code.lines().map(str::trim).peekable();
    // Skip leading blank lines and YAML frontmatter (--- ... ---)
    while let Some(&line) = lines.peek() {
        if line.is_empty() {
            lines.next();
            continue;
        }
        if line == "---" {
            lines.next();
            for inner in lines.by_ref() {
                if inner == "---" {
                    break;
                }
            }
            continue;
        }
        if line.starts_with("%%") {
            lines.next();
            continue;
        }
        break;
    }
    lines.find(|line| !line.is_empty() && !line.starts_with("%%"))
}

pub fn mermaid_diagram_label(code: &str) -> &'static str {
    let Some(first) = first_mermaid_directive_line(code) else {
        return "Mermaid 图表";
    };
    let lower = first.to_ascii_lowercase();
    if lower.starts_with("sequencediagram") || lower.starts_with("zenuml") {
        "时序图"
    } else if lower.starts_with("classdiagram") {
        "类图"
    } else if lower.starts_with("flowchart") || lower.starts_with("graph") {
        "流程图"
    } else if lower.starts_with("mindmap") {
        "思维导图"
    } else if lower.starts_with("statediagram") {
        "状态图"
    } else if lower.starts_with("erdiagram") {
        "ER 图"
    } else if lower.starts_with("gantt") {
        "甘特图"
    } else if lower.starts_with("pie") {
        "饼图"
    } else if lower.starts_with("timeline") {
        "时间线"
    } else if lower.starts_with("gitgraph") {
        "Git 分支图"
    } else if lower.starts_with("journey") {
        "用户旅程图"
    } else if lower.starts_with("quadrantchart") {
        "四象限图"
    } else if lower.starts_with("requirementdiagram") {
        "需求图"
    } else if lower.starts_with("c4") {
        "C4 架构图"
    } else if lower.starts_with("architecture") {
        "架构图"
    } else if lower.starts_with("kanban") {
        "看板"
    } else if lower.starts_with("sankey") {
        "桑基图"
    } else if lower.starts_with("xychart") {
        "XY 图表"
    } else if lower.starts_with("radar") {
        "雷达图"
    } else if lower.starts_with("treemap") {
        "树图"
    } else if lower.starts_with("block") || lower.starts_with("packet") {
        "结构图"
    } else {
        "Mermaid 图表"
    }
}

pub fn is_mermaid_block(lang: &str, code: &str) -> bool {
    let lang_token = lang
        .trim()
        .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        lang_token.as_str(),
        "mermaid"
            | "mmd"
            | "sequence"
            | "sequencediagram"
            | "flowchart"
            | "classdiagram"
            | "mindmap"
            | "statediagram"
            | "erdiagram"
            | "gantt"
            | "gitgraph"
    ) {
        return true;
    }
    if !matches!(
        lang_token.as_str(),
        "" | "text" | "txt" | "plain" | "plaintext" | "diagram" | "chart"
    ) {
        return false;
    }
    let Some(first_line) = first_mermaid_directive_line(code) else {
        return false;
    };
    let lower = first_line.to_ascii_lowercase();
    const MERMAID_HEADERS: [&str; 26] = [
        "statediagram-v2",
        "statediagram",
        "flowchart",
        "graph ",
        "graph\t",
        "sequencediagram",
        "classdiagram-v2",
        "classdiagram",
        "erdiagram",
        "gantt",
        "pie",
        "mindmap",
        "gitgraph",
        "timeline",
        "journey",
        "quadrantchart",
        "requirementdiagram",
        "c4context",
        "c4container",
        "c4component",
        "c4dynamic",
        "c4deployment",
        "architecture-beta",
        "kanban",
        "sankey-beta",
        "xychart-beta",
    ];
    lower == "graph"
        || MERMAID_HEADERS
            .iter()
            .any(|prefix| lower.starts_with(prefix))
}

fn system_svg_fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    static FONTDB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    FONTDB
        .get_or_init(|| {
            let mut db = resvg::usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

fn mermaid_theme_for_mode(mode: ThemeMode) -> mermaid_rs_renderer::Theme {
    let mut t = mermaid_rs_renderer::Theme::modern();
    t.font_family = "PingFang SC, Inter, Helvetica Neue, Arial, sans-serif".to_string();
    t.font_size = 13.5;
    match mode {
        ThemeMode::Light => {
            t.background = "#f7f7fa".to_string();
            t.primary_color = "#e5eefc".to_string();
            t.primary_border_color = "#6ea3e3".to_string();
            t.primary_text_color = "#18191c".to_string();
            t.text_color = "#18191c".to_string();
            t.line_color = "#5c606b".to_string();
            t.secondary_color = "#efeff3".to_string();
            t.tertiary_color = "#f6f6f8".to_string();
            t.edge_label_background = "#f7f7fa".to_string();
            t.cluster_background = "#efeff3".to_string();
            t.cluster_border = "#c5c5cf".to_string();
            t.sequence_actor_fill = "#e5eefc".to_string();
            t.sequence_actor_border = "#6ea3e3".to_string();
            t.sequence_actor_line = "#8e929e".to_string();
            t.sequence_note_fill = "#fdf3dc".to_string();
            t.sequence_note_border = "#d9b468".to_string();
        }
        ThemeMode::Dark => {
            t.background = "#16181d".to_string();
            t.primary_color = "#1f2b42".to_string();
            t.primary_border_color = "#4b7fd1".to_string();
            t.primary_text_color = "#e8eaed".to_string();
            t.text_color = "#e8eaed".to_string();
            t.line_color = "#9aa0a8".to_string();
            t.secondary_color = "#1e2028".to_string();
            t.tertiary_color = "#181a20".to_string();
            t.edge_label_background = "#1b1d24".to_string();
            t.cluster_background = "#1b1d24".to_string();
            t.cluster_border = "#3c4150".to_string();
            t.sequence_actor_fill = "#1f2b42".to_string();
            t.sequence_actor_border = "#4b7fd1".to_string();
            t.sequence_actor_line = "#6b7078".to_string();
            t.sequence_note_fill = "#332a18".to_string();
            t.sequence_note_border = "#9c7b38".to_string();
        }
    }
    t
}

fn rasterize_svg_str(
    svg: &str,
    bg_color: Option<resvg::tiny_skia::Color>,
) -> Result<(ColorImage, [f32; 2]), String> {
    let opt = resvg::usvg::Options {
        font_family: "PingFang SC".to_string(),
        fontdb: system_svg_fontdb(),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(svg, &opt)
        .map_err(|err| format!("SVG 解析失败：{err}"))?;

    let logical_size = tree.size();
    let logical_w = logical_size.width().max(1.0);
    let logical_h = logical_size.height().max(1.0);
    let max_edge = 4096.0_f32;
    let scale = (2.0_f32)
        .min(max_edge / logical_w)
        .min(max_edge / logical_h)
        .max(0.5);

    let px_w = (logical_w * scale).ceil().max(1.0) as u32;
    let px_h = (logical_h * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px_w, px_h)
        .ok_or_else(|| "无法分配 SVG 渲染画布".to_string())?;

    if let Some(bg) = bg_color {
        pixmap.fill(bg);
    }

    let mut pixmap_mut = pixmap.as_mut();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap_mut,
    );

    let image = ColorImage::from_rgba_premultiplied(
        [px_w as usize, px_h as usize],
        pixmap.data(),
    );
    Ok((image, [logical_w, logical_h]))
}

fn rasterize_mermaid_diagram(
    source: &str,
    mode: ThemeMode,
) -> Result<(ColorImage, [f32; 2]), String> {
    let parsed = mermaid_rs_renderer::parse_mermaid(source)
        .map_err(|err| format!("Mermaid 语法解析失败：{err}"))?;
    let m_theme = mermaid_theme_for_mode(mode);
    let layout_cfg = mermaid_rs_renderer::LayoutConfig::default();
    let layout = mermaid_rs_renderer::compute_layout(&parsed.graph, &m_theme, &layout_cfg);
    let svg = mermaid_rs_renderer::render_svg(&layout, &m_theme, &layout_cfg);

    let bg = match mode {
        ThemeMode::Light => resvg::tiny_skia::Color::from_rgba8(247, 247, 250, 255),
        ThemeMode::Dark => resvg::tiny_skia::Color::from_rgba8(22, 24, 29, 255),
    };
    rasterize_svg_str(&svg, Some(bg))
}

enum DiagramCacheEntry {
    Loading,
    ReadyImage(ColorImage, [f32; 2]),
    ReadyTexture(TextureHandle, [f32; 2]),
    Error(String),
}

type MermaidCacheMap = HashMap<(u64, ThemeMode), DiagramCacheEntry>;

fn mermaid_cache() -> &'static Mutex<MermaidCacheMap> {
    static CACHE: OnceLock<Mutex<MermaidCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn render_mermaid_block(ui: &mut Ui, source: &str) {
    let mode = theme::current_mode();
    let src_hash = hash_str(source);
    let key = (src_hash, mode);
    let diagram_label = mermaid_diagram_label(source);

    let show_source_id = ui.scope_id().with(("mermaid-src-toggle", src_hash));
    let actual_size_id = ui.scope_id().with(("mermaid-actual-size", src_hash));
    let mut show_source = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(show_source_id).unwrap_or(false));
    let mut actual_size = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(actual_size_id).unwrap_or(false));

    let mut trigger_render = false;
    let render_result = {
        let mut cache = mermaid_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.get_mut(&key) {
            if matches!(entry, DiagramCacheEntry::ReadyImage(_, _))
                && let Some(DiagramCacheEntry::ReadyImage(img, logical_size)) = cache.remove(&key)
            {
                let tex = ui.ctx().load_texture(
                    format!("mermaid-{}-{mode:?}", key.0),
                    img,
                    TextureOptions::LINEAR,
                );
                cache.insert(key, DiagramCacheEntry::ReadyTexture(tex, logical_size));
            }
            match cache.get(&key) {
                Some(DiagramCacheEntry::Loading) => Ok(None),
                Some(DiagramCacheEntry::ReadyTexture(tex, logical_size)) => {
                    Ok(Some((tex.id(), *logical_size)))
                }
                Some(DiagramCacheEntry::Error(err)) => Err(err.clone()),
                _ => Ok(None),
            }
        } else {
            if cache.len() >= 64 {
                cache.clear();
            }
            cache.insert(key, DiagramCacheEntry::Loading);
            trigger_render = true;
            Ok(None)
        }
    };

    if trigger_render {
        let source_owned = source.to_string();
        let ctx_clone = ui.ctx().clone();
        std::thread::spawn(move || {
            let built = rasterize_mermaid_diagram(&source_owned, mode);
            {
                let mut cache = mermaid_cache().lock().unwrap_or_else(|e| e.into_inner());
                let entry = match built {
                    Ok((img, logical_size)) => DiagramCacheEntry::ReadyImage(img, logical_size),
                    Err(err) => DiagramCacheEntry::Error(err),
                };
                cache.insert(key, entry);
            }
            ctx_clone.request_repaint();
        });
    }

    match render_result {
        Ok(Some((tex_id, [logical_w, logical_h]))) => {
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    let max_w = (ui.available_width() - 4.0).max(200.0);
                    ui.horizontal(|ui| {
                        Frame::new()
                            .fill(theme::accent_bg())
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(diagram_label)
                                        .size(11.0)
                                        .color(theme::accent()),
                                );
                            });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let toggle_label = if show_source { "查看图表" } else { "查看源码" };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(toggle_label)
                                            .size(11.0)
                                            .color(theme::text_secondary()),
                                    )
                                    .fill(theme::bg_inset())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                show_source = !show_source;
                                ui.ctx().data_mut(|d| d.insert_temp(show_source_id, show_source));
                            }
                            if !show_source && logical_w > max_w {
                                ui.add_space(4.0);
                                let zoom_label = if actual_size { "适配宽度" } else { "原始比例" };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(zoom_label)
                                                .size(11.0)
                                                .color(theme::text_secondary()),
                                        )
                                        .fill(theme::bg_inset())
                                        .stroke(Stroke::new(1.0, theme::border()))
                                        .corner_radius(CornerRadius::same(4)),
                                    )
                                    .clicked()
                                {
                                    actual_size = !actual_size;
                                    ui.ctx().data_mut(|d| d.insert_temp(actual_size_id, actual_size));
                                }
                            }
                        });
                    });
                    ui.add_space(8.0);

                    if show_source {
                        Frame::new()
                            .fill(theme::bg_code_block())
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new(source.trim_end())
                                        .monospace()
                                        .size(12.0)
                                        .color(theme::text_primary()),
                                );
                            });
                    } else if actual_size && logical_w > max_w {
                        egui::ScrollArea::horizontal()
                            .id_salt(("mermaid-hscroll", src_hash))
                            .show(ui, |ui| {
                                ui.image((tex_id, egui::vec2(logical_w, logical_h)));
                            });
                    } else {
                        let display_size = if logical_w > max_w {
                            let ratio = max_w / logical_w;
                            egui::vec2(max_w, logical_h * ratio)
                        } else {
                            egui::vec2(logical_w, logical_h)
                        };
                        ui.centered_and_justified(|ui| {
                            ui.image((tex_id, display_size));
                        });
                    }
                });
            ui.add_space(10.0);
        }
        Ok(None) => {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("正在后台渲染 {diagram_label}…"))
                                .size(12.0)
                                .color(theme::text_secondary()),
                        );
                    });
                });
            ui.add_space(10.0);
        }
        Err(err) => {
            Frame::new()
                .fill(theme::bg_code_block())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("{diagram_label} 渲染回退源码（{err}）"))
                            .size(11.5)
                            .color(theme::orange()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(source.trim_end())
                            .monospace()
                            .size(12.5)
                            .color(theme::text_primary()),
                    );
                });
            ui.add_space(10.0);
        }
    }
}

type SvgCacheMap = HashMap<(u64, ThemeMode), DiagramCacheEntry>;

fn svg_preview_cache() -> &'static Mutex<SvgCacheMap> {
    static CACHE: OnceLock<Mutex<SvgCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn render_svg_preview(ui: &mut Ui, svg_source: &str) {
    let mode = theme::current_mode();
    let key = (hash_str(svg_source), mode);

    let mut trigger_render = false;
    let render_result = {
        let mut cache = svg_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.get_mut(&key) {
            if matches!(entry, DiagramCacheEntry::ReadyImage(_, _))
                && let Some(DiagramCacheEntry::ReadyImage(img, logical_size)) = cache.remove(&key)
            {
                let tex = ui.ctx().load_texture(
                    format!("svg-{}-{mode:?}", key.0),
                    img,
                    TextureOptions::LINEAR,
                );
                cache.insert(key, DiagramCacheEntry::ReadyTexture(tex, logical_size));
            }
            match cache.get(&key) {
                Some(DiagramCacheEntry::Loading) => Ok(None),
                Some(DiagramCacheEntry::ReadyTexture(tex, logical_size)) => {
                    Ok(Some((tex.id(), *logical_size)))
                }
                Some(DiagramCacheEntry::Error(err)) => Err(err.clone()),
                _ => Ok(None),
            }
        } else {
            if cache.len() >= 64 {
                cache.clear();
            }
            cache.insert(key, DiagramCacheEntry::Loading);
            trigger_render = true;
            Ok(None)
        }
    };

    if trigger_render {
        let svg_owned = svg_source.to_string();
        let ctx_clone = ui.ctx().clone();
        std::thread::spawn(move || {
            let built = rasterize_svg_str(&svg_owned, None);
            {
                let mut cache = svg_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
                let entry = match built {
                    Ok((img, logical_size)) => DiagramCacheEntry::ReadyImage(img, logical_size),
                    Err(err) => DiagramCacheEntry::Error(err),
                };
                cache.insert(key, entry);
            }
            ctx_clone.request_repaint();
        });
    }

    match render_result {
        Ok(Some((tex_id, [logical_w, logical_h]))) => {
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    let max_w = (ui.available_width() - 8.0).max(200.0);
                    let display_size = if logical_w > max_w {
                        let ratio = max_w / logical_w;
                        egui::vec2(max_w, logical_h * ratio)
                    } else {
                        egui::vec2(logical_w, logical_h)
                    };
                    ui.centered_and_justified(|ui| {
                        ui.image((tex_id, display_size));
                    });
                });
        }
        Ok(None) => {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("正在后台渲染 SVG 预览…")
                                .size(12.5)
                                .color(theme::text_secondary()),
                        );
                    });
                });
        }
        Err(err) => {
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.label(RichText::new(err).size(12.5).color(theme::orange()));
                });
        }
    }
}

enum MarkdownImageEntry {
    Loading,
    ReadyImage(ColorImage, [f32; 2]),
    ReadyTexture(TextureHandle, [f32; 2]),
    Error(String),
}

fn markdown_image_cache() -> &'static Mutex<HashMap<String, MarkdownImageEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, MarkdownImageEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(val) = hex.and_then(|s| u8::from_str_radix(s, 16).ok()) {
                out.push(val);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut chunk = [0u8; 4];
    let mut len = 0usize;
    for b in clean {
        if b == b'=' {
            break;
        }
        let v = val(b).ok_or_else(|| "无效的 Base64 图片数据".to_string())?;
        chunk[len] = v;
        len += 1;
        if len == 4 {
            out.push((chunk[0] << 2) | (chunk[1] >> 4));
            out.push((chunk[1] << 4) | (chunk[2] >> 2));
            out.push((chunk[2] << 6) | chunk[3]);
            len = 0;
        }
    }
    if len == 2 {
        out.push((chunk[0] << 2) | (chunk[1] >> 4));
    } else if len == 3 {
        out.push((chunk[0] << 2) | (chunk[1] >> 4));
        out.push((chunk[1] << 4) | (chunk[2] >> 2));
    }
    Ok(out)
}

fn decode_image_bytes(bytes: &[u8], hint_ext: Option<&str>) -> Result<(ColorImage, [f32; 2]), String> {
    let looks_svg = hint_ext.is_some_and(|e| e.eq_ignore_ascii_case("svg"))
        || bytes
            .iter()
            .take(512)
            .copied()
            .collect::<Vec<_>>()
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b"<svg"));
    if looks_svg {
        let svg_text =
            std::str::from_utf8(bytes).map_err(|_| "SVG 文件不是有效的 UTF-8 文本".to_string())?;
        return rasterize_svg_str(svg_text, None);
    }

    let img = image::load_from_memory(bytes).map_err(|err| format!("图片解码失败：{err}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let color = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
    Ok((color, [w as f32, h as f32]))
}

fn load_markdown_image_data(
    src: &str,
    base_dir: Option<&Path>,
) -> Result<(ColorImage, [f32; 2]), String> {
    let trimmed = src.trim();
    if let Some(rest) = trimmed.strip_prefix("data:") {
        let (meta, payload) = rest
            .split_once(',')
            .ok_or_else(|| "无效的 data URI 图片".to_string())?;
        let is_svg_mime = meta.to_ascii_lowercase().contains("svg");
        let bytes = if meta.to_ascii_lowercase().contains(";base64") {
            decode_base64(payload)?
        } else {
            percent_decode_path(payload).into_bytes()
        };
        return decode_image_bytes(&bytes, if is_svg_mime { Some("svg") } else { None });
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let output = Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "10",
                "--max-filesize",
                "10485760",
                trimmed,
            ])
            .output()
            .map_err(|err| format!("网络图片下载失败：{err}"))?;
        if !output.status.success() {
            return Err(format!("无法加载远程图片：{trimmed}"));
        }
        let hint_ext = trimmed
            .split('?')
            .next()
            .and_then(|u| Path::new(u).extension())
            .and_then(|e| e.to_str());
        return decode_image_bytes(&output.stdout, hint_ext);
    }

    let clean_path = trimmed
        .strip_prefix("file://")
        .unwrap_or(trimmed)
        .split(['?', '#'])
        .next()
        .unwrap_or(trimmed);
    let decoded = percent_decode_path(clean_path);
    let raw_path = Path::new(&decoded);
    let resolved = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else if let Some(dir) = base_dir {
        dir.join(raw_path)
    } else {
        raw_path.to_path_buf()
    };

    let metadata = fs::metadata(&resolved)
        .map_err(|_| format!("找不到图片文件：{}", resolved.display()))?;
    if metadata.len() > MAX_PREVIEW_BYTES {
        return Err("图片体积超过 10 MiB 预览限制".to_string());
    }
    let bytes = fs::read(&resolved).map_err(|err| format!("读取图片失败：{err}"))?;
    let ext = resolved.extension().and_then(|e| e.to_str());
    decode_image_bytes(&bytes, ext)
}

fn extract_html_img_tags(html: &str) -> Vec<(String, String)> {
    let mut results = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel_idx) = lower[search_from..].find("<img") {
        let start = search_from + rel_idx;
        let Some(rel_end) = html[start..].find('>') else {
            break;
        };
        let tag = &html[start..=start + rel_end];
        search_from = start + rel_end + 1;
        if let Some(src) = extract_html_attr(tag, "src") {
            let alt = extract_html_attr(tag, "alt").unwrap_or_default();
            results.push((src, alt));
        }
    }
    results
}

fn extract_html_attr(tag: &str, attr_name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let pos = lower.find(&needle)?;
    let rest = tag[pos + needle.len()..].trim_start();
    if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split('"').next().map(str::to_string)
    } else if let Some(quoted) = rest.strip_prefix('\'') {
        quoted.split('\'').next().map(str::to_string)
    } else {
        rest.split(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .next()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }
}

fn render_markdown_image(ui: &mut Ui, src: &str, alt: &str, title: &str, base_dir: Option<&Path>) {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return;
    }

    let is_remote = trimmed.starts_with("http://") || trimmed.starts_with("https://");
    let cache_key = if is_remote || trimmed.starts_with("data:") {
        trimmed.to_string()
    } else {
        let base_str = base_dir
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("local::{base_str}::{trimmed}")
    };

    let mut trigger_async_load = false;
    let state_snapshot = {
        let mut cache = markdown_image_cache().lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 128 {
            cache.clear();
        }
        match cache.get_mut(&cache_key) {
            Some(MarkdownImageEntry::ReadyTexture(tex, size)) => Ok(Some((tex.id(), *size))),
            Some(MarkdownImageEntry::ReadyImage(_, _)) => {
                if let Some(MarkdownImageEntry::ReadyImage(img, size)) = cache.remove(&cache_key) {
                    let tex = ui.ctx().load_texture(
                        format!("md-img-{}", hash_str(&cache_key)),
                        img,
                        TextureOptions::LINEAR,
                    );
                    let id = tex.id();
                    cache.insert(cache_key.clone(), MarkdownImageEntry::ReadyTexture(tex, size));
                    Ok(Some((id, size)))
                } else {
                    Ok(None)
                }
            }
            Some(MarkdownImageEntry::Loading) => Ok(None),
            Some(MarkdownImageEntry::Error(err)) => Err(err.clone()),
            None => {
                cache.insert(cache_key.clone(), MarkdownImageEntry::Loading);
                trigger_async_load = true;
                Ok(None)
            }
        }
    };

    if trigger_async_load {
        let src_owned = trimmed.to_string();
        let base_dir_owned = base_dir.map(Path::to_path_buf);
        let key_owned = cache_key.clone();
        let ctx_clone = ui.ctx().clone();
        std::thread::spawn(move || {
            let res = load_markdown_image_data(&src_owned, base_dir_owned.as_deref());
            {
                let mut cache = markdown_image_cache().lock().unwrap_or_else(|e| e.into_inner());
                let entry = match res {
                    Ok((img, size)) => MarkdownImageEntry::ReadyImage(img, size),
                    Err(err) => MarkdownImageEntry::Error(err),
                };
                cache.insert(key_owned, entry);
            }
            ctx_clone.request_repaint();
        });
    }

    match state_snapshot {
        Ok(Some((tex_id, [logical_w, logical_h]))) => {
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(10))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    let max_w = (ui.available_width() - 4.0).max(200.0);
                    let display_size = if logical_w > max_w {
                        let ratio = max_w / logical_w;
                        egui::vec2(max_w, logical_h * ratio)
                    } else {
                        egui::vec2(logical_w, logical_h)
                    };
                    ui.vertical_centered(|ui| {
                        let resp = ui.image((tex_id, display_size));
                        if !title.is_empty() {
                            resp.on_hover_text(title);
                        }
                        if !alt.trim().is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(alt.trim())
                                    .size(11.5)
                                    .color(theme::text_muted()),
                            );
                        }
                    });
                });
            ui.add_space(10.0);
        }
        Ok(None) => {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(12, 8))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("正在加载图片：{trimmed}"))
                                .size(12.0)
                                .color(theme::text_secondary()),
                        );
                    });
                });
            ui.add_space(8.0);
        }
        Err(err) => {
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(12, 8))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    let label = if alt.trim().is_empty() {
                        format!("图片加载失败（{err}）")
                    } else {
                        format!("图片 [{}] 加载失败（{err}）", alt.trim())
                    };
                    ui.label(RichText::new(label).size(12.0).color(theme::orange()));
                });
            ui.add_space(8.0);
        }
    }
}

enum HtmlPreviewEntry {
    Loading,
    ReadyImage(ColorImage, [f32; 2]),
    ReadyTexture(TextureHandle, [f32; 2]),
    Error(String),
}

fn html_preview_cache() -> &'static Mutex<HashMap<(PathBuf, u64), HtmlPreviewEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<(PathBuf, u64), HtmlPreviewEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn find_headless_browser() -> Option<PathBuf> {
    let candidates = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ];
    for path in candidates {
        let p = Path::new(path);
        if p.exists() {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn trim_uniform_bottom_rows(rgba: &image::RgbaImage, keep_padding: u32) -> image::RgbaImage {
    let (w, h) = rgba.dimensions();
    if w == 0 || h <= keep_padding {
        return rgba.clone();
    }
    let bg_pixel = *rgba.get_pixel(0, h - 1);
    let mut last_content_y = 0u32;
    'outer: for y in (0..h).rev() {
        for x in (0..w).step_by(4) {
            let p = rgba.get_pixel(x, y);
            let diff = p.0[0].abs_diff(bg_pixel.0[0]) as u16
                + p.0[1].abs_diff(bg_pixel.0[1]) as u16
                + p.0[2].abs_diff(bg_pixel.0[2]) as u16;
            if diff > 12 {
                last_content_y = y;
                break 'outer;
            }
        }
    }
    let cropped_h = (last_content_y + 1 + keep_padding).min(h).max(200.min(h));
    if cropped_h >= h {
        return rgba.clone();
    }
    image::imageops::crop_imm(rgba, 0, 0, w, cropped_h).to_image()
}

fn render_html_via_headless_browser(
    doc_path: &Path,
    content: &str,
    is_dirty: bool,
) -> Result<(ColorImage, [f32; 2]), String> {
    let browser = find_headless_browser()
        .ok_or_else(|| "未检测到本机 Chrome/Edge/Chromium，可点击上方按钮在系统浏览器打开".to_string())?;

    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let out_png = std::env::temp_dir().join(format!("fun-copilot-cli-html-{unique}.png"));

    let mut temp_html: Option<PathBuf> = None;
    let target_path = if is_dirty {
        let tmp = std::env::temp_dir().join(format!("fun-copilot-cli-html-{unique}.html"));
        let with_base = if let Some(parent) = doc_path.parent() {
            let base_href = format!("file://{}/", parent.display());
            if content.contains("<head>") {
                content.replacen("<head>", &format!("<head><base href=\"{base_href}\">"), 1)
            } else {
                format!("<base href=\"{base_href}\">{content}")
            }
        } else {
            content.to_string()
        };
        fs::write(&tmp, with_base).map_err(|err| format!("写入临时 HTML 失败：{err}"))?;
        temp_html = Some(tmp.clone());
        tmp
    } else {
        doc_path.to_path_buf()
    };

    let file_url = format!("file://{}", target_path.display());
    let status = Command::new(&browser)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--hide-scrollbars",
            "--force-device-scale-factor=2",
            "--window-size=1280,1800",
            "--virtual-time-budget=2500",
            &format!("--screenshot={}", out_png.display()),
            &file_url,
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|err| format!("启动无头浏览器失败：{err}"))?;

    if let Some(tmp) = temp_html {
        let _ = fs::remove_file(tmp);
    }

    if !status.success() || !out_png.exists() {
        let _ = fs::remove_file(&out_png);
        return Err("无头浏览器渲染 HTML 失败".to_string());
    }

    let bytes = fs::read(&out_png).map_err(|err| format!("读取渲染结果失败：{err}"))?;
    let _ = fs::remove_file(&out_png);

    let decoded =
        image::load_from_memory(&bytes).map_err(|err| format!("解码渲染图片失败：{err}"))?;
    let trimmed = trim_uniform_bottom_rows(&decoded.to_rgba8(), 64);
    let (px_w, px_h) = trimmed.dimensions();
    let logical = [px_w as f32 / 2.0, px_h as f32 / 2.0];
    let color_image = ColorImage::from_rgba_unmultiplied(
        [px_w as usize, px_h as usize],
        trimmed.as_raw(),
    );
    Ok((color_image, logical))
}

pub fn render_html_preview(ui: &mut Ui, doc: &OpenDocument) {
    let key = (doc.path.clone(), hash_str(&doc.content));

    // Compact action bar for HTML preview
    ui.horizontal(|ui| {
        if ui
            .button(RichText::new("在浏览器中打开").size(12.0))
            .clicked()
        {
            #[cfg(target_os = "macos")]
            let _ = Command::new("open").arg(&doc.path).spawn();
            #[cfg(target_os = "linux")]
            let _ = Command::new("xdg-open").arg(&doc.path).spawn();
        }
        if ui
            .button(RichText::new("重新渲染").size(12.0))
            .clicked()
        {
            let mut cache = html_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
            cache.remove(&key);
        }
    });
    ui.add_space(8.0);

    let mut trigger_render = false;
    let state_snapshot = {
        let mut cache = html_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.get_mut(&key) {
            if let HtmlPreviewEntry::ReadyImage(img, logical) = entry {
                let tex = ui.ctx().load_texture(
                    format!("html-preview-{}-{}", doc.name, key.1),
                    img.clone(),
                    TextureOptions::LINEAR,
                );
                let size = *logical;
                *entry = HtmlPreviewEntry::ReadyTexture(tex, size);
            }
            match entry {
                HtmlPreviewEntry::Loading => Ok(None),
                HtmlPreviewEntry::ReadyTexture(tex, logical) => Ok(Some((tex.id(), *logical))),
                HtmlPreviewEntry::Error(err) => Err(err.clone()),
                HtmlPreviewEntry::ReadyImage(_, _) => unreachable!(),
            }
        } else {
            if cache.len() >= 16 {
                cache.clear();
            }
            cache.insert(key.clone(), HtmlPreviewEntry::Loading);
            trigger_render = true;
            Ok(None)
        }
    };

    if trigger_render {
        let path_clone = doc.path.clone();
        let content_clone = doc.content.clone();
        let dirty = doc.is_dirty();
        let ctx_clone = ui.ctx().clone();
        std::thread::spawn(move || {
            let result = render_html_via_headless_browser(&path_clone, &content_clone, dirty);
            {
                let mut cache = html_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
                let next = match result {
                    Ok((img, logical)) => HtmlPreviewEntry::ReadyImage(img, logical),
                    Err(err) => HtmlPreviewEntry::Error(err),
                };
                cache.insert((path_clone, hash_str(&content_clone)), next);
            }
            ctx_clone.request_repaint();
        });
    }

    match state_snapshot {
        Ok(Some((tex_id, [logical_w, logical_h]))) => {
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    let max_w = ui.available_width().max(240.0);
                    let scale = if logical_w > max_w {
                        max_w / logical_w
                    } else {
                        1.0
                    };
                    ui.image((tex_id, egui::vec2(logical_w * scale, logical_h * scale)));
                });
        }
        Ok(None) => {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(16, 14))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("正在渲染 HTML 页面预览…")
                                .size(13.0)
                                .color(theme::text_secondary()),
                        );
                    });
                });
        }
        Err(err) => {
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(err)
                            .size(12.5)
                            .color(theme::orange()),
                    );
                });
        }
    }
}

#[derive(Clone, Debug)]
enum MarkdownBlock {
    Heading {
        level: HeadingLevel,
        text: String,
    },
    Paragraph(String),
    BlockQuote(String),
    ListItem(String),
    CodeBlock {
        code: String,
    },
    Mermaid(String),
    Table(MarkdownTable),
    Image {
        url: String,
        alt: String,
        title: String,
    },
    Rule,
}

pub struct CachedMarkdown {
    hash: u64,
    blocks: Vec<MarkdownBlock>,
    last_width: f32,
    block_heights: Vec<Option<f32>>,
}

impl CachedMarkdown {
    pub fn parse(source: &str, hash: u64) -> Self {
        let blocks = parse_markdown_blocks(source);
        let block_heights = vec![None; blocks.len()];
        Self {
            hash,
            blocks,
            last_width: 0.0,
            block_heights,
        }
    }

    #[cfg(test)]
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }
}

fn parse_markdown_blocks(source: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut heading_level: Option<HeadingLevel> = None;
    let mut in_code_block = false;
    let mut code_block_lang = String::new();
    let mut in_blockquote = false;
    let mut in_list_item = false;
    let mut in_image = false;
    let mut image_url = String::new();
    let mut image_title = String::new();
    let mut image_alt = String::new();
    let mut current_text = String::new();
    let mut code_buffer = String::new();
    let mut active_table: Option<MarkdownTable> = None;
    let mut in_table_head = false;
    let mut current_row: Vec<String> = Vec::new();
    let mut in_table_cell = false;
    let mut current_cell = String::new();

    let flush_text = |blocks: &mut Vec<MarkdownBlock>,
                      text: &mut String,
                      heading: Option<HeadingLevel>,
                      blockquote: bool,
                      list_item: bool| {
        if text.trim().is_empty() {
            text.clear();
            return;
        }
        let content = std::mem::take(text);
        if let Some(level) = heading {
            blocks.push(MarkdownBlock::Heading {
                level,
                text: content,
            });
        } else if blockquote {
            blocks.push(MarkdownBlock::BlockQuote(content));
        } else if list_item {
            blocks.push(MarkdownBlock::ListItem(content));
        } else {
            blocks.push(MarkdownBlock::Paragraph(content));
        }
    };

    for event in Parser::new_ext(source, markdown_options()) {
        match event {
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                in_image = true;
                image_url = dest_url.to_string();
                image_title = title.to_string();
                image_alt.clear();
            }
            Event::End(TagEnd::Image) => {
                in_image = false;
                blocks.push(MarkdownBlock::Image {
                    url: std::mem::take(&mut image_url),
                    alt: std::mem::take(&mut image_alt),
                    title: std::mem::take(&mut image_title),
                });
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                let imgs = extract_html_img_tags(&html);
                if !imgs.is_empty() {
                    flush_text(
                        &mut blocks,
                        &mut current_text,
                        heading_level,
                        in_blockquote,
                        in_list_item,
                    );
                    for (src, alt) in imgs {
                        blocks.push(MarkdownBlock::Image {
                            url: src,
                            alt,
                            title: String::new(),
                        });
                    }
                }
            }
            Event::Start(Tag::Table(alignments)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                active_table = Some(MarkdownTable {
                    alignments,
                    headers: Vec::new(),
                    rows: Vec::new(),
                });
            }
            Event::End(TagEnd::Table) => {
                if let Some(table) = active_table.take() {
                    blocks.push(MarkdownBlock::Table(table));
                }
                in_table_head = false;
                in_table_cell = false;
                current_row.clear();
                current_cell.clear();
            }
            Event::Start(Tag::TableHead) => {
                in_table_head = true;
                current_row.clear();
            }
            Event::End(TagEnd::TableHead) => {
                if let Some(table) = active_table.as_mut() {
                    table.headers = std::mem::take(&mut current_row);
                }
                in_table_head = false;
            }
            Event::Start(Tag::TableRow) => {
                current_row.clear();
            }
            Event::End(TagEnd::TableRow) => {
                if let Some(table) = active_table.as_mut() {
                    let row = std::mem::take(&mut current_row);
                    if in_table_head {
                        table.headers = row;
                    } else {
                        table.rows.push(row);
                    }
                }
            }
            Event::Start(Tag::TableCell) => {
                in_table_cell = true;
                current_cell.clear();
            }
            Event::End(TagEnd::TableCell) => {
                in_table_cell = false;
                current_row.push(std::mem::take(&mut current_cell));
            }
            Event::Start(Tag::Heading { level, .. }) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                heading_level = Some(level);
            }
            Event::End(TagEnd::Heading(_)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                heading_level = None;
            }
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                in_blockquote = true;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                in_blockquote = false;
            }
            Event::Start(Tag::Item) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                in_list_item = true;
            }
            Event::End(TagEnd::Item) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                in_list_item = false;
            }
            Event::TaskListMarker(checked) => {
                let marker = if checked { "☑ " } else { "☐ " };
                if in_table_cell {
                    current_cell.push_str(marker);
                } else {
                    current_text.push_str(marker);
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                in_code_block = true;
                code_block_lang = match kind {
                    CodeBlockKind::Fenced(lang) => lang.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                code_buffer.clear();
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                let code = std::mem::take(&mut code_buffer);
                let lang = std::mem::take(&mut code_block_lang);
                if is_mermaid_block(&lang, &code) {
                    blocks.push(MarkdownBlock::Mermaid(code));
                } else {
                    blocks.push(MarkdownBlock::CodeBlock { code });
                }
            }
            Event::Text(text) => {
                if in_image {
                    image_alt.push_str(&text);
                } else if in_code_block {
                    code_buffer.push_str(&text);
                } else if in_table_cell {
                    current_cell.push_str(&text);
                } else {
                    current_text.push_str(&text);
                }
            }
            Event::Code(code) => {
                if in_image {
                    image_alt.push_str(&code);
                } else if in_code_block {
                    code_buffer.push_str(&code);
                } else if in_table_cell {
                    current_cell.push_str(&code);
                } else {
                    current_text.push_str(&code);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if in_code_block {
                    code_buffer.push('\n');
                } else if in_table_cell {
                    current_cell.push('\n');
                } else {
                    current_text.push('\n');
                }
            }
            Event::Rule => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    in_list_item,
                );
                blocks.push(MarkdownBlock::Rule);
            }
            _ => {}
        }
    }
    flush_text(
        &mut blocks,
        &mut current_text,
        heading_level,
        in_blockquote,
        in_list_item,
    );
    blocks
}

fn render_single_markdown_block(
    ui: &mut Ui,
    block: &MarkdownBlock,
    block_idx: usize,
    base_dir: Option<&Path>,
) {
    match block {
        MarkdownBlock::Heading { level, text } => {
            let (size, top_space) = match level {
                HeadingLevel::H1 => (24.0, 4.0),
                HeadingLevel::H2 => (18.0, 16.0),
                HeadingLevel::H3 => (15.5, 12.0),
                _ => (14.0, 8.0),
            };
            ui.add_space(top_space);
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .size(size)
                        .strong()
                        .color(theme::text_primary()),
                )
                .wrap(),
            );
            ui.add_space(6.0);
        }
        MarkdownBlock::BlockQuote(content) => {
            let quote_w = ui.available_width().max(160.0);
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(14, 10))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.set_max_width((quote_w - 28.0).max(120.0));
                    ui.horizontal_top(|ui| {
                        let (bar, _) = ui.allocate_exact_size(
                            egui::vec2(3.0, 18.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(bar, 2, theme::accent());
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(content)
                                        .size(13.5)
                                        .color(theme::text_secondary()),
                                )
                                .wrap(),
                            );
                        });
                    });
                });
            ui.add_space(8.0);
        }
        MarkdownBlock::ListItem(content) => {
            ui.horizontal_top(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new("•").size(13.5).color(theme::accent()));
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(content)
                                .size(13.5)
                                .color(theme::text_secondary()),
                        )
                        .wrap(),
                    );
                });
            });
            ui.add_space(3.0);
        }
        MarkdownBlock::Paragraph(content) => {
            ui.add(
                egui::Label::new(
                    RichText::new(content)
                        .size(13.5)
                        .color(theme::text_secondary()),
                )
                .wrap(),
            );
            ui.add_space(8.0);
        }
        MarkdownBlock::CodeBlock { code } => {
            Frame::new()
                .fill(theme::bg_code_block())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::horizontal()
                        .id_salt(("md-code-block", block_idx))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(code.trim_end())
                                    .monospace()
                                    .size(12.5)
                                    .color(theme::text_primary()),
                            );
                        });
                });
            ui.add_space(10.0);
        }
        MarkdownBlock::Mermaid(code) => {
            render_mermaid_block(ui, code);
        }
        MarkdownBlock::Table(table) => {
            render_markdown_table(ui, table);
        }
        MarkdownBlock::Image { url, alt, title } => {
            render_markdown_image(ui, url, alt, title, base_dir);
        }
        MarkdownBlock::Rule => {
            ui.add_space(6.0);
            ui.painter().hline(
                ui.available_rect_before_wrap().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, theme::border()),
            );
            ui.add_space(10.0);
        }
    }
}

pub fn render_markdown_doc(ui: &mut Ui, doc: &mut OpenDocument) {
    let content_max_w = ui.available_width().max(180.0);
    ui.set_max_width(content_max_w);

    let needs_parse = doc
        .markdown_cache
        .as_ref()
        .is_none_or(|c| c.hash != doc.content_hash);
    if needs_parse {
        doc.markdown_cache = Some(CachedMarkdown::parse(&doc.content, doc.content_hash));
    }

    let base_dir = doc.path.parent().map(Path::to_path_buf);
    let Some(cache) = doc.markdown_cache.as_mut() else {
        return;
    };

    if (content_max_w - cache.last_width).abs() > 4.0 {
        cache.last_width = content_max_w;
        cache.block_heights.fill(None);
    }

    let clip_rect = ui.clip_rect().expand(180.0);
    for (idx, block) in cache.blocks.iter().enumerate() {
        let start_y = ui.cursor().top();
        if let Some(known_h) = cache.block_heights[idx] {
            let est_rect = Rect::from_min_size(
                Pos2::new(ui.cursor().left(), start_y),
                egui::vec2(content_max_w, known_h),
            );
            if !clip_rect.intersects(est_rect) {
                ui.allocate_exact_size(egui::vec2(content_max_w, known_h), egui::Sense::hover());
                continue;
            }
        }
        render_single_markdown_block(ui, block, idx, base_dir.as_deref());
        let measured_h = (ui.cursor().top() - start_y).max(1.0);
        cache.block_heights[idx] = Some(measured_h);
    }
}

#[allow(dead_code)]
pub fn markdown_text(source: &str) -> String {
    let mut output = String::new();
    for event in Parser::new(source) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let hashes = match level {
                    HeadingLevel::H1 => "#",
                    HeadingLevel::H2 => "##",
                    HeadingLevel::H3 => "###",
                    HeadingLevel::H4 => "####",
                    HeadingLevel::H5 => "#####",
                    HeadingLevel::H6 => "######",
                };
                output.push_str(&format!("\n{hashes} "));
            }
            Event::End(TagEnd::Paragraph) => output.push_str("\n\n"),
            Event::Text(text) | Event::Code(text) | Event::Html(text) => output.push_str(&text),
            Event::SoftBreak | Event::HardBreak => output.push('\n'),
            Event::Start(Tag::Item) => output.push_str("\n• "),
            Event::End(TagEnd::Item) => output.push('\n'),
            _ => {}
        }
    }
    output.trim().to_string()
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
        let table = super::MarkdownTable {
            alignments: vec![pulldown_cmark::Alignment::Left, pulldown_cmark::Alignment::Left],
            headers: vec!["项目".to_string(), "内容".to_string()],
            rows: vec![vec![
                "需求类型".to_string(),
                "公版 / 通用，含很长一段需要换行的需求范围说明文本".to_string(),
            ]],
        };
        let widths = super::compute_table_column_widths(&table, 600.0);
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
        assert!(super::is_mermaid_block("mermaid", "graph TD\nA-->B"));
        assert!(super::is_mermaid_block("", "stateDiagram-v2\n[*] --> Idle"));
        assert!(!super::is_mermaid_block("rust", "fn main() {}"));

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
            super::rasterize_mermaid_diagram(diagram, crate::model::ThemeMode::Light)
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
                super::is_mermaid_block("", src),
                "untagged block should be detected for {expected_label}"
            );
            assert!(
                super::is_mermaid_block("text", src),
                "text-fenced block should be detected for {expected_label}"
            );
            assert_eq!(super::mermaid_diagram_label(src), expected_label);
            let (img, [w, h]) =
                super::rasterize_mermaid_diagram(src, crate::model::ThemeMode::Light)
                    .unwrap_or_else(|e| panic!("{expected_label} should rasterize: {e}"));
            assert!(img.width() > 0 && img.height() > 0, "{expected_label} image empty");
            assert!(w > 0.0 && h > 0.0, "{expected_label} logical size invalid");
        }
        assert!(!super::is_mermaid_block("text", "普通文本块，不是图表"));

        // 2. HTML <img> extraction & SVG/data-URI image decoding
        let imgs = super::extract_html_img_tags(
            r#"<p><img src="./assets/demo.svg" alt="架构图" width="400" /></p>"#,
        );
        assert_eq!(imgs, vec![("./assets/demo.svg".to_string(), "架构图".to_string())]);

        let svg_data_uri = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='64' height='32'><rect width='64' height='32' fill='%232f6fd6'/></svg>";
        let (img, [w, h]) = super::load_markdown_image_data(svg_data_uri, None)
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
        let docs_node = cache
            .nodes
            .iter()
            .find(|n| n.name == "docs")
            .expect("docs dir should exist");
        assert!(!docs_node.collapsed);
        let sub_node = docs_node
            .children
            .iter()
            .find(|n| n.name == "sub")
            .expect("sub dir should exist");
        assert!(!sub_node.collapsed);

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
}
