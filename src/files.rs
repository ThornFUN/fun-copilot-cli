use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::path::{Component, Path, PathBuf};

use egui::{Color32, ColorImage, CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};

use crate::git;
use crate::theme;

const MAX_PREVIEW_BYTES: u64 = 10 * 1024 * 1024;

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
    Markdown,
    Text,
    Image(ColorImage),
}

pub struct OpenDocument {
    pub path: PathBuf,
    pub name: String,
    pub content: String,
    pub saved_content: String,
    pub kind: DocumentKind,
    pub markdown_preview: bool,
    #[allow(dead_code)]
    pub git_status: Option<String>,
    pub texture: Option<egui::TextureHandle>,
}

impl OpenDocument {
    pub fn is_dirty(&self) -> bool {
        !matches!(self.kind, DocumentKind::Image(_)) && self.content != self.saved_content
    }

    pub fn save(&mut self) -> Result<(), String> {
        if matches!(self.kind, DocumentKind::Image(_)) {
            return Ok(());
        }
        fs::write(&self.path, &self.content)
            .map_err(|error| format!("保存文件失败（{}）：{error}", self.name))?;
        self.saved_content = self.content.clone();
        Ok(())
    }
}

pub struct ProjectFilesCache {
    pub root_dir: PathBuf,
    pub nodes: Vec<FileTreeNode>,
    pub open_docs: Vec<OpenDocument>,
    pub active_doc: Option<PathBuf>,
    pub selected_path: Option<PathBuf>,
    pub git_status: HashMap<String, String>,
    pub error: Option<String>,
}

impl ProjectFilesCache {
    pub fn load(root_dir: &Path) -> Self {
        let mut cache = Self {
            root_dir: root_dir.to_path_buf(),
            nodes: Vec::new(),
            open_docs: Vec::new(),
            active_doc: None,
            selected_path: None,
            git_status: HashMap::new(),
            error: None,
        };
        cache.refresh();
        if let Some(first_md) = cache.find_initial_doc() {
            cache.open_file(&first_md);
        }
        cache
    }

    pub fn refresh(&mut self) {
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
            kind: DocumentKind::Image(ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            )),
            markdown_preview: false,
            git_status: status,
            texture: None,
        });
    }
    if bytes.contains(&0) {
        return Err("暂不支持预览二进制文件".to_string());
    }
    let content =
        String::from_utf8(bytes).map_err(|_| "文件不是有效的 UTF-8 文本".to_string())?;
    let md = is_markdown(path);
    Ok(OpenDocument {
        path: path.to_path_buf(),
        name,
        saved_content: content.clone(),
        content,
        kind: if md {
            DocumentKind::Markdown
        } else {
            DocumentKind::Text
        },
        markdown_preview: md,
        git_status: status,
        texture: None,
    })
}

pub fn render_markdown(ui: &mut Ui, source: &str) {
    let mut heading_level: Option<HeadingLevel> = None;
    let mut in_code_block = false;
    let mut in_blockquote = false;
    let mut in_list_item = false;
    let mut current_text = String::new();
    let mut code_buffer = String::new();

    let flush_paragraph = |ui: &mut Ui,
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
            let (size, top_space) = match level {
                HeadingLevel::H1 => (24.0, 4.0),
                HeadingLevel::H2 => (18.0, 16.0),
                HeadingLevel::H3 => (15.5, 12.0),
                _ => (14.0, 8.0),
            };
            ui.add_space(top_space);
            ui.label(
                RichText::new(content)
                    .size(size)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            ui.add_space(6.0);
        } else if blockquote {
            Frame::new()
                .fill(theme::BG_INSET)
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(14, 10))
                .stroke(Stroke::new(1.0, theme::BORDER))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (bar, _) = ui.allocate_exact_size(
                            egui::vec2(3.0, 20.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(bar, 2, theme::ACCENT);
                        ui.label(
                            RichText::new(content)
                                .size(13.5)
                                .color(theme::TEXT_SECONDARY),
                        );
                    });
                });
            ui.add_space(8.0);
        } else if list_item {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new("•").color(theme::ACCENT));
                ui.label(
                    RichText::new(content)
                        .size(13.5)
                        .color(theme::TEXT_SECONDARY),
                );
            });
            ui.add_space(3.0);
        } else {
            ui.label(
                RichText::new(content)
                    .size(13.5)
                    .color(theme::TEXT_SECONDARY),
            );
            ui.add_space(8.0);
        }
    };

    for event in Parser::new(source) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
                heading_level = Some(level);
            }
            Event::End(TagEnd::Heading(_)) => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
                heading_level = None;
            }
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
                in_blockquote = true;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
                in_blockquote = false;
            }
            Event::Start(Tag::Item) => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
                in_list_item = true;
            }
            Event::End(TagEnd::Item) => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
                in_list_item = false;
            }
            Event::Start(Tag::CodeBlock(_)) => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
                in_code_block = true;
                code_buffer.clear();
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                let code = std::mem::take(&mut code_buffer);
                Frame::new()
                    .fill(theme::BG_CODE_BLOCK)
                    .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                    .inner_margin(Margin::symmetric(14, 12))
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new(code.trim_end())
                                .monospace()
                                .size(12.5)
                                .color(theme::TEXT_PRIMARY),
                        );
                    });
                ui.add_space(10.0);
            }
            Event::Text(text) => {
                if in_code_block {
                    code_buffer.push_str(&text);
                } else {
                    current_text.push_str(&text);
                }
            }
            Event::Code(code) => {
                if in_code_block {
                    code_buffer.push_str(&code);
                } else {
                    current_text.push('`');
                    current_text.push_str(&code);
                    current_text.push('`');
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if in_code_block {
                    code_buffer.push('\n');
                } else {
                    current_text.push('\n');
                }
            }
            Event::Rule => {
                flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
                ui.add_space(6.0);
                ui.painter().hline(
                    ui.available_rect_before_wrap().x_range(),
                    ui.cursor().top(),
                    Stroke::new(1.0, theme::BORDER),
                );
                ui.add_space(10.0);
            }
            _ => {}
        }
    }
    flush_paragraph(ui, &mut current_text, heading_level, in_blockquote, in_list_item);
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
        "M" => theme::BLUE,
        "A" | "U" => theme::GREEN,
        "D" => theme::RED,
        _ => theme::TEXT_MUTED,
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
}
