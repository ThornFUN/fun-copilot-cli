use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[derive(Clone, Debug)]
pub struct GitRef {
    pub name: String,
    pub full_name: String,
    pub kind: String,
    pub current: bool,
}

#[derive(Clone, Debug)]
pub struct GitCommit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub author_email: String,
    pub authored: String,
    pub relative_time: String,
    pub subject: String,
    pub refs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ChangedFile {
    pub path: String,
    #[allow(dead_code)]
    pub old_path: Option<String>,
    pub status: String,
}

#[derive(Clone, Debug)]
pub struct Repository {
    pub root: PathBuf,
    pub branch: String,
    pub refs: Vec<GitRef>,
}

#[derive(Clone, Debug)]
pub struct ParsedCommitBody {
    pub prose: String,
    pub structured_fields: Vec<(String, String)>,
    pub co_authors: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CommitDetail {
    pub commit: GitCommit,
    #[allow(dead_code)]
    pub body: String,
    pub parsed_body: ParsedCommitBody,
    pub files: Vec<ChangedFile>,
    pub file_tree: Vec<ChangedFileTreeNode>,
}

#[derive(Clone, Debug)]
pub struct RefTreeNode {
    pub id: String,
    pub label: String,
    pub full_ref: Option<String>,
    pub is_current: bool,
    pub is_tag: bool,
    pub is_head: bool,
    pub children: Vec<RefTreeNode>,
}

#[derive(Clone, Debug)]
pub struct ChangedFileTreeNode {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub file_count: usize,
    pub status: Option<String>,
    pub children: Vec<ChangedFileTreeNode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
    Modified,
    HunkHeader,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideBySideRow {
    pub left_num: Option<usize>,
    pub left_text: String,
    pub right_num: Option<usize>,
    pub right_text: String,
    pub kind: DiffLineKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GitViewTab {
    #[default]
    Log,
    Changes,
}

#[derive(Clone, Debug, Default)]
pub struct LocalChanges {
    pub tracked: Vec<ChangedFile>,
    pub tracked_tree: Vec<ChangedFileTreeNode>,
    pub unversioned: Vec<ChangedFile>,
    pub unversioned_tree: Vec<ChangedFileTreeNode>,
}

impl LocalChanges {
    pub fn total_count(&self) -> usize {
        self.tracked.len() + self.unversioned.len()
    }

    pub fn all_paths(&self) -> Vec<String> {
        self.tracked
            .iter()
            .chain(self.unversioned.iter())
            .map(|f| f.path.clone())
            .collect()
    }

    pub fn find_file(&self, path: &str) -> Option<&ChangedFile> {
        self.tracked
            .iter()
            .chain(self.unversioned.iter())
            .find(|f| f.path == path)
    }
}

#[derive(Clone, Debug)]
pub struct FileDiffModalState {
    pub file_path: String,
    pub commit_hash: String,
    pub parent_hash: Option<String>,
    pub status: String,
    pub is_working_tree: bool,
    pub full_context: bool,
    pub rows: Vec<SideBySideRow>,
    pub added_count: usize,
    pub removed_count: usize,
    pub is_binary: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct ProjectGitCache {
    pub view_tab: GitViewTab,
    pub repository: Option<Repository>,
    pub ref_tree: Vec<RefTreeNode>,
    pub collapsed_ref_nodes: HashSet<String>,
    pub collapsed_file_dirs: HashSet<String>,
    pub collapsed_local_dirs: HashSet<String>,
    pub selected_ref: Option<String>,
    pub query: String,
    all_commits: Vec<GitCommit>,
    pub commits: Vec<GitCommit>,
    pub selected_commit: Option<String>,
    pub detail: Option<CommitDetail>,
    pub selected_file: Option<String>,
    pub diff: String,
    pub local_changes: LocalChanges,
    pub selected_local_file: Option<String>,
    pub local_diff_preview: Option<FileDiffModalState>,
    pub diff_modal: Option<FileDiffModalState>,
    pub diff_split_ratio: f32,
    pub error: Option<String>,
    pub loaded: bool,
}

impl ProjectGitCache {
    pub fn load_for_dir(dir: &Path) -> Self {
        let mut cache = Self::default();
        cache.reload(dir);
        cache
    }

    pub fn reload(&mut self, dir: &Path) {
        self.loaded = true;
        match inspect(dir) {
            Ok(repo) => {
                self.ref_tree = build_ref_tree(&repo);
                self.repository = Some(repo);
                self.error = None;
                self.refresh_local_changes();
                self.refresh_commits();
            }
            Err(err) => {
                self.repository = None;
                self.ref_tree.clear();
                self.all_commits.clear();
                self.commits.clear();
                self.selected_commit = None;
                self.detail = None;
                self.selected_file = None;
                self.diff.clear();
                self.local_changes = LocalChanges::default();
                self.selected_local_file = None;
                self.local_diff_preview = None;
                self.diff_modal = None;
                self.error = Some(err);
            }
        }
    }

    pub fn refresh_local_changes(&mut self) {
        let Some(root) = self.repository.as_ref().map(|r| r.root.clone()) else {
            self.local_changes = LocalChanges::default();
            self.selected_local_file = None;
            self.local_diff_preview = None;
            return;
        };
        self.local_changes = local_changes(&root);
        let keep = self
            .selected_local_file
            .as_deref()
            .is_some_and(|p| self.local_changes.find_file(p).is_some());
        if keep {
            if let Some(path) = self.selected_local_file.clone() {
                let full_ctx = self
                    .local_diff_preview
                    .as_ref()
                    .is_none_or(|d| d.full_context);
                self.select_local_file(&path, full_ctx);
            }
        } else {
            let first = self.local_changes.all_paths().into_iter().next();
            self.selected_local_file = first.clone();
            if let Some(path) = first {
                self.select_local_file(&path, true);
            } else {
                self.local_diff_preview = None;
            }
        }
    }

    pub fn select_local_file(&mut self, file_path: &str, full_context: bool) {
        let Some(root) = self.repository.as_ref().map(|r| r.root.clone()) else {
            return;
        };
        self.selected_local_file = Some(file_path.to_string());
        let status = self
            .local_changes
            .find_file(file_path)
            .map(|f| f.status.clone())
            .unwrap_or_else(|| "M".to_string());
        let is_unversioned = status == "U";
        self.local_diff_preview = Some(working_tree_file_diff(
            &root,
            file_path,
            &status,
            is_unversioned,
            full_context,
        ));
    }

    pub fn open_local_diff_modal(&mut self, file_path: &str, full_context: bool) {
        self.select_local_file(file_path, full_context);
        self.diff_modal = self.local_diff_preview.clone();
    }

    pub fn refresh_commits(&mut self) {
        let Some(root) = self.repository.as_ref().map(|r| r.root.clone()) else {
            return;
        };
        match commits(&root, self.selected_ref.as_deref(), "") {
            Ok(list) => {
                self.all_commits = list;
                self.error = None;
                // Force detail reload on explicit refresh
                self.detail = None;
                self.apply_search_filter();
            }
            Err(err) => {
                self.all_commits.clear();
                self.commits.clear();
                self.detail = None;
                self.selected_file = None;
                self.diff.clear();
                self.error = Some(err);
            }
        }
    }

    pub fn apply_search_filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.commits = self
            .all_commits
            .iter()
            .filter(|commit| {
                query.is_empty()
                    || commit.hash.to_lowercase().contains(&query)
                    || commit.author.to_lowercase().contains(&query)
                    || commit.subject.to_lowercase().contains(&query)
                    || commit.author_email.to_lowercase().contains(&query)
            })
            .take(200)
            .cloned()
            .collect();

        let keep = self
            .selected_commit
            .as_ref()
            .is_some_and(|h| self.commits.iter().any(|c| &c.hash == h));
        if keep && self.detail.is_some() {
            return;
        }
        if !keep {
            self.selected_commit = self.commits.first().map(|c| c.hash.clone());
        }
        if let Some(hash) = self.selected_commit.clone() {
            self.select_commit(&hash);
        } else {
            self.detail = None;
            self.selected_file = None;
            self.diff.clear();
        }
    }

    pub fn select_commit(&mut self, hash: &str) {
        let Some(root) = self.repository.as_ref().map(|r| r.root.clone()) else {
            return;
        };
        self.selected_commit = Some(hash.to_string());
        self.diff_modal = None;
        match commit_detail(&root, hash) {
            Ok(detail) => {
                let first_file = detail.files.first().map(|f| f.path.clone());
                self.detail = Some(detail);
                self.selected_file = first_file.clone();
                self.diff.clear();
                self.error = None;
                if let Some(file) = first_file {
                    self.select_file(&file);
                }
            }
            Err(err) => {
                self.detail = None;
                self.selected_file = None;
                self.diff.clear();
                self.error = Some(err);
            }
        }
    }

    pub fn select_file(&mut self, file_path: &str) {
        let (Some(root), Some(hash)) = (
            self.repository.as_ref().map(|r| r.root.clone()),
            self.selected_commit.clone(),
        ) else {
            return;
        };
        self.selected_file = Some(file_path.to_string());
        match file_diff(&root, &hash, file_path) {
            Ok(diff) => {
                self.diff = diff;
                self.error = None;
            }
            Err(err) => {
                self.diff.clear();
                self.error = Some(err);
            }
        }
    }

    pub fn open_diff_modal(&mut self, file_path: &str, full_context: bool) {
        let (Some(root), Some(hash)) = (
            self.repository.as_ref().map(|r| r.root.clone()),
            self.selected_commit.clone(),
        ) else {
            return;
        };
        self.selected_file = Some(file_path.to_string());
        let parent_hash = self
            .detail
            .as_ref()
            .and_then(|d| d.commit.parents.first().cloned());
        let status = self
            .detail
            .as_ref()
            .and_then(|d| d.files.iter().find(|f| f.path == file_path))
            .map(|f| f.status.clone())
            .unwrap_or_else(|| "M".to_string());

        let context_lines = if full_context { 999_999 } else { 5 };
        match file_diff_with_context(&root, &hash, file_path, context_lines) {
            Ok(raw_diff) => {
                let is_binary = raw_diff.lines().any(|line| {
                    line.starts_with("Binary files ") || line.starts_with("GIT binary patch")
                });
                let (rows, added_count, removed_count) = if is_binary {
                    (Vec::new(), 0, 0)
                } else {
                    parse_unified_diff_side_by_side(&raw_diff)
                };
                self.diff_modal = Some(FileDiffModalState {
                    file_path: file_path.to_string(),
                    commit_hash: hash,
                    parent_hash,
                    status,
                    is_working_tree: false,
                    full_context,
                    rows,
                    added_count,
                    removed_count,
                    is_binary,
                    error: None,
                });
            }
            Err(err) => {
                self.diff_modal = Some(FileDiffModalState {
                    file_path: file_path.to_string(),
                    commit_hash: hash,
                    parent_hash,
                    status,
                    is_working_tree: false,
                    full_context,
                    rows: Vec::new(),
                    added_count: 0,
                    removed_count: 0,
                    is_binary: false,
                    error: Some(err),
                });
            }
        }
    }
}

pub fn inspect(path: &Path) -> Result<Repository, String> {
    let root = git_output(path, ["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(root.trim());
    let branch = git_output(&root, ["symbolic-ref", "--quiet", "--short", "HEAD"])
        .unwrap_or_default()
        .trim()
        .to_string();
    let refs = git_output(
        &root,
        [
            "for-each-ref",
            "--format=%(refname)%09%(HEAD)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;

    Ok(Repository {
        root,
        branch,
        refs: parse_refs(&refs),
    })
}

pub fn working_tree_status(path: &Path) -> HashMap<String, String> {
    let Ok(output) = git_output(
        path,
        ["-c", "core.quotepath=false", "status", "--porcelain", "-uall"],
    ) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for line in output.lines() {
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let mut rel = line[3..].trim();
        if let Some((_, new_name)) = rel.split_once(" -> ") {
            rel = new_name;
        }
        let rel = rel.trim_matches('"').to_string();
        let badge = if code.contains('?') {
            "U"
        } else if code.contains('D') {
            "D"
        } else if code.contains('A') {
            "A"
        } else if code.contains('M') || code.contains('R') {
            "M"
        } else {
            continue;
        };
        map.insert(rel, badge.to_string());
    }
    map
}

pub fn local_changes(path: &Path) -> LocalChanges {
    let Ok(output) = git_output(
        path,
        ["-c", "core.quotepath=false", "status", "--porcelain", "-uall"],
    ) else {
        return LocalChanges::default();
    };
    let mut tracked = Vec::new();
    let mut unversioned = Vec::new();

    for line in output.lines() {
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let raw_path = line[3..].trim();
        let (old_path, rel) = if let Some((old_name, new_name)) = raw_path.split_once(" -> ") {
            (
                Some(old_name.trim_matches('"').to_string()),
                new_name.trim_matches('"').to_string(),
            )
        } else {
            (None, raw_path.trim_matches('"').to_string())
        };

        if code == "??" {
            unversioned.push(ChangedFile {
                path: rel,
                old_path: None,
                status: "U".to_string(),
            });
            continue;
        }

        let status = if code.contains('D') {
            "D"
        } else if code.contains('A') {
            "A"
        } else if code.contains('R') {
            "R"
        } else if code.contains('M') || code.contains('U') || code.contains('T') {
            "M"
        } else {
            continue;
        };

        tracked.push(ChangedFile {
            path: rel,
            old_path,
            status: status.to_string(),
        });
    }

    tracked.sort_by(|a, b| a.path.cmp(&b.path));
    unversioned.sort_by(|a, b| a.path.cmp(&b.path));
    let tracked_tree = build_changed_file_tree(&tracked);
    let unversioned_tree = build_changed_file_tree(&unversioned);

    LocalChanges {
        tracked,
        tracked_tree,
        unversioned,
        unversioned_tree,
    }
}

pub fn working_tree_file_diff(
    root: &Path,
    file_path: &str,
    status: &str,
    is_unversioned: bool,
    full_context: bool,
) -> FileDiffModalState {
    if is_unversioned {
        let full_path = root.join(file_path);
        match std::fs::read(&full_path) {
            Ok(bytes) => {
                const MAX_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
                if bytes.len() > MAX_PREVIEW_BYTES {
                    return FileDiffModalState {
                        file_path: file_path.to_string(),
                        commit_hash: "Working Tree".to_string(),
                        parent_hash: None,
                        status: status.to_string(),
                        is_working_tree: true,
                        full_context,
                        rows: Vec::new(),
                        added_count: 0,
                        removed_count: 0,
                        is_binary: false,
                        error: Some("文件超过 2MB，暂不支持预览".to_string()),
                    };
                }
                let check_len = bytes.len().min(8192);
                if bytes[..check_len].contains(&0) {
                    return FileDiffModalState {
                        file_path: file_path.to_string(),
                        commit_hash: "Working Tree".to_string(),
                        parent_hash: None,
                        status: status.to_string(),
                        is_working_tree: true,
                        full_context,
                        rows: Vec::new(),
                        added_count: 0,
                        removed_count: 0,
                        is_binary: true,
                        error: None,
                    };
                }
                let text = String::from_utf8_lossy(&bytes);
                let mut rows = Vec::new();
                for (idx, line) in text.lines().enumerate() {
                    rows.push(SideBySideRow {
                        left_num: None,
                        left_text: String::new(),
                        right_num: Some(idx + 1),
                        right_text: line.strip_suffix('\r').unwrap_or(line).to_string(),
                        kind: DiffLineKind::Added,
                    });
                }
                let added_count = rows.len();
                return FileDiffModalState {
                    file_path: file_path.to_string(),
                    commit_hash: "Working Tree".to_string(),
                    parent_hash: None,
                    status: status.to_string(),
                    is_working_tree: true,
                    full_context,
                    rows,
                    added_count,
                    removed_count: 0,
                    is_binary: false,
                    error: None,
                };
            }
            Err(err) => {
                return FileDiffModalState {
                    file_path: file_path.to_string(),
                    commit_hash: "Working Tree".to_string(),
                    parent_hash: None,
                    status: status.to_string(),
                    is_working_tree: true,
                    full_context,
                    rows: Vec::new(),
                    added_count: 0,
                    removed_count: 0,
                    is_binary: false,
                    error: Some(format!("读取未跟踪文件失败：{err}")),
                };
            }
        }
    }

    let context_lines = if full_context { 999_999 } else { 5 };
    let diff_res = git_output_owned(
        root,
        &[
            "diff".to_string(),
            "--no-color".to_string(),
            "--no-ext-diff".to_string(),
            format!("-U{context_lines}"),
            "HEAD".to_string(),
            "--".to_string(),
            file_path.to_string(),
        ],
    )
    .or_else(|_| {
        // Fallback for repositories without an initial commit yet
        git_output_owned(
            root,
            &[
                "diff".to_string(),
                "--no-color".to_string(),
                "--no-ext-diff".to_string(),
                "--cached".to_string(),
                format!("-U{context_lines}"),
                "--".to_string(),
                file_path.to_string(),
            ],
        )
    });

    match diff_res {
        Ok(raw_diff) => {
            let is_binary = raw_diff.lines().any(|line| {
                line.starts_with("Binary files ") || line.starts_with("GIT binary patch")
            });
            let (rows, added_count, removed_count) = if is_binary {
                (Vec::new(), 0, 0)
            } else {
                parse_unified_diff_side_by_side(&raw_diff)
            };
            FileDiffModalState {
                file_path: file_path.to_string(),
                commit_hash: "Working Tree".to_string(),
                parent_hash: Some("HEAD".to_string()),
                status: status.to_string(),
                is_working_tree: true,
                full_context,
                rows,
                added_count,
                removed_count,
                is_binary,
                error: None,
            }
        }
        Err(err) => FileDiffModalState {
            file_path: file_path.to_string(),
            commit_hash: "Working Tree".to_string(),
            parent_hash: Some("HEAD".to_string()),
            status: status.to_string(),
            is_working_tree: true,
            full_context,
            rows: Vec::new(),
            added_count: 0,
            removed_count: 0,
            is_binary: false,
            error: Some(err),
        },
    }
}

pub fn valid_ref(reference: &str) -> bool {
    !reference.is_empty()
        && !reference.starts_with('-')
        && !reference
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
}

pub fn commits(
    path: &Path,
    selected_ref: Option<&str>,
    query: &str,
) -> Result<Vec<GitCommit>, String> {
    let mut args = vec![
        "log".to_string(),
        "--date=iso-strict".to_string(),
        "--format=%H%x00%P%x00%an%x00%ae%x00%aI%x00%ar%x00%s%x00%D".to_string(),
        "--max-count=500".to_string(),
    ];
    if let Some(selected_ref) = selected_ref {
        if !valid_ref(selected_ref) {
            return Err("无效的分支或引用名".to_string());
        }
        args.push(selected_ref.to_string());
    } else {
        args.push("--all".to_string());
    }
    args.push("--".to_string());

    let output = git_output_owned(path, &args)?;
    let query = query.trim().to_lowercase();
    Ok(output
        .lines()
        .filter_map(parse_commit_line)
        .filter(|commit| {
            query.is_empty()
                || format!(
                    "{} {} {} {}",
                    commit.hash, commit.author, commit.subject, commit.author_email
                )
                .to_lowercase()
                .contains(&query)
        })
        .take(200)
        .collect())
}

pub fn commit_detail(path: &Path, hash: &str) -> Result<CommitDetail, String> {
    if !valid_hash(hash) {
        return Err("提交哈希无效".to_string());
    }
    let output = git_output(
        path,
        [
            "show",
            "-s",
            "--format=%H%x00%P%x00%an%x00%ae%x00%aI%x00%ar%x00%s%x00%D%x00%b",
            hash,
        ],
    )?;
    let fields = output.splitn(9, '\0').collect::<Vec<_>>();
    if fields.len() != 9 {
        return Err("Git 提交响应无效".to_string());
    }
    let commit = GitCommit {
        hash: fields[0].to_string(),
        parents: fields[1].split_whitespace().map(str::to_string).collect(),
        author: fields[2].to_string(),
        author_email: fields[3].to_string(),
        authored: fields[4].to_string(),
        relative_time: fields[5].to_string(),
        subject: fields[6].to_string(),
        refs: fields[7]
            .split(", ")
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect(),
    };
    let body = fields[8].trim().to_string();
    let parsed_body = parse_commit_body(&body);
    let changed = git_output(
        path,
        [
            "diff-tree",
            "--root",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-M",
            "-z",
            hash,
        ],
    )?;
    let files = parse_changed_files(&changed)?;
    let file_tree = build_changed_file_tree(&files);

    Ok(CommitDetail {
        commit,
        body,
        parsed_body,
        files,
        file_tree,
    })
}

pub fn file_diff(path: &Path, hash: &str, file_path: &str) -> Result<String, String> {
    file_diff_with_context(path, hash, file_path, 3)
}

pub fn file_diff_with_context(
    path: &Path,
    hash: &str,
    file_path: &str,
    context_lines: usize,
) -> Result<String, String> {
    if !valid_hash(hash) {
        return Err("提交哈希无效".to_string());
    }
    if file_path.is_empty() {
        return Err("Git 文件路径不能为空".to_string());
    }
    git_output_owned(
        path,
        &[
            "show".to_string(),
            "--format=".to_string(),
            "--no-color".to_string(),
            "--no-ext-diff".to_string(),
            "--find-renames".to_string(),
            format!("-U{context_lines}"),
            hash.to_string(),
            "--".to_string(),
            file_path.to_string(),
        ],
    )
}

/// Parses a unified diff output into aligned side-by-side rows with line numbers.
pub fn parse_unified_diff_side_by_side(diff: &str) -> (Vec<SideBySideRow>, usize, usize) {
    let mut rows = Vec::new();
    let mut added_count = 0usize;
    let mut removed_count = 0usize;

    let mut left_num = 0usize;
    let mut right_num = 0usize;
    let mut in_hunk = false;
    let mut removed_buf: Vec<(usize, String)> = Vec::new();
    let mut added_buf: Vec<(usize, String)> = Vec::new();

    let flush_buffers = |rows: &mut Vec<SideBySideRow>,
                         removed_buf: &mut Vec<(usize, String)>,
                         added_buf: &mut Vec<(usize, String)>| {
        let paired = removed_buf.len().min(added_buf.len());
        for i in 0..paired {
            rows.push(SideBySideRow {
                left_num: Some(removed_buf[i].0),
                left_text: std::mem::take(&mut removed_buf[i].1),
                right_num: Some(added_buf[i].0),
                right_text: std::mem::take(&mut added_buf[i].1),
                kind: DiffLineKind::Modified,
            });
        }
        for (ln, text) in removed_buf.drain(..).skip(paired) {
            rows.push(SideBySideRow {
                left_num: Some(ln),
                left_text: text,
                right_num: None,
                right_text: String::new(),
                kind: DiffLineKind::Removed,
            });
        }
        for (rn, text) in added_buf.drain(..).skip(paired) {
            rows.push(SideBySideRow {
                left_num: None,
                left_text: String::new(),
                right_num: Some(rn),
                right_text: text,
                kind: DiffLineKind::Added,
            });
        }
    };

    for raw_line in diff.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.starts_with("@@ ") {
            flush_buffers(&mut rows, &mut removed_buf, &mut added_buf);
            if let Some((l_start, r_start)) = parse_hunk_header(line) {
                left_num = l_start;
                right_num = r_start;
                in_hunk = true;
                rows.push(SideBySideRow {
                    left_num: None,
                    left_text: line.to_string(),
                    right_num: None,
                    right_text: line.to_string(),
                    kind: DiffLineKind::HunkHeader,
                });
            }
            continue;
        }
        if !in_hunk {
            continue;
        }
        if line.starts_with("diff --git ") {
            flush_buffers(&mut rows, &mut removed_buf, &mut added_buf);
            in_hunk = false;
            continue;
        }
        if line.starts_with("\\ No newline at end of file") {
            continue;
        }

        if let Some(rest) = line.strip_prefix('-') {
            removed_buf.push((left_num, rest.to_string()));
            left_num += 1;
            removed_count += 1;
        } else if let Some(rest) = line.strip_prefix('+') {
            added_buf.push((right_num, rest.to_string()));
            right_num += 1;
            added_count += 1;
        } else {
            flush_buffers(&mut rows, &mut removed_buf, &mut added_buf);
            let rest = line.strip_prefix(' ').unwrap_or(line);
            rows.push(SideBySideRow {
                left_num: Some(left_num),
                left_text: rest.to_string(),
                right_num: Some(right_num),
                right_text: rest.to_string(),
                kind: DiffLineKind::Context,
            });
            left_num += 1;
            right_num += 1;
        }
    }
    flush_buffers(&mut rows, &mut removed_buf, &mut added_buf);

    (rows, added_count, removed_count)
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    // Format: @@ -old_start[,old_count] +new_start[,new_count] @@ ...
    let rest = line.strip_prefix("@@ ")?;
    let end = rest.find(" @@")?;
    let range_part = &rest[..end];
    let mut parts = range_part.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let left_start = old_part
        .split(',')
        .next()?
        .parse::<usize>()
        .ok()?
        .max(1);
    let right_start = new_part
        .split(',')
        .next()?
        .parse::<usize>()
        .ok()?
        .max(1);
    Some((left_start, right_start))
}

/// Computes the changed UTF-8 byte ranges `(left_start..left_end, right_start..right_end)`
/// between two modified lines for inline character-level diff highlighting.
pub fn inline_diff_spans(left: &str, right: &str) -> ((usize, usize), (usize, usize)) {
    let left_chars: Vec<(usize, char)> = left.char_indices().collect();
    let right_chars: Vec<(usize, char)> = right.char_indices().collect();

    let mut prefix = 0usize;
    while prefix < left_chars.len()
        && prefix < right_chars.len()
        && left_chars[prefix].1 == right_chars[prefix].1
    {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix + prefix < left_chars.len()
        && suffix + prefix < right_chars.len()
        && left_chars[left_chars.len() - 1 - suffix].1
            == right_chars[right_chars.len() - 1 - suffix].1
    {
        suffix += 1;
    }

    let left_start = left_chars.get(prefix).map_or(left.len(), |(i, _)| *i);
    let left_end = if suffix == 0 {
        left.len()
    } else {
        left_chars[left_chars.len() - suffix].0
    };

    let right_start = right_chars.get(prefix).map_or(right.len(), |(i, _)| *i);
    let right_end = if suffix == 0 {
        right.len()
    } else {
        right_chars[right_chars.len() - suffix].0
    };

    ((left_start, left_end), (right_start, right_end))
}

pub fn build_ref_tree(repo: &Repository) -> Vec<RefTreeNode> {
    let mut roots = Vec::new();
    let head_label = if repo.branch.is_empty() {
        "HEAD (detached)".to_string()
    } else {
        format!("HEAD ({})", repo.branch)
    };
    roots.push(RefTreeNode {
        id: "ref:head".to_string(),
        label: head_label,
        full_ref: Some("HEAD".to_string()),
        is_current: true,
        is_tag: false,
        is_head: true,
        children: Vec::new(),
    });

    let local_refs: Vec<&GitRef> = repo.refs.iter().filter(|r| r.kind == "local").collect();
    let remote_refs: Vec<&GitRef> = repo.refs.iter().filter(|r| r.kind == "remote").collect();
    let tag_refs: Vec<&GitRef> = repo.refs.iter().filter(|r| r.kind == "tag").collect();

    if !local_refs.is_empty() {
        roots.push(RefTreeNode {
            id: "group:local".to_string(),
            label: "Local".to_string(),
            full_ref: None,
            is_current: false,
            is_tag: false,
            is_head: false,
            children: build_nested_ref_nodes("local", &local_refs, false),
        });
    }
    if !remote_refs.is_empty() {
        roots.push(RefTreeNode {
            id: "group:remote".to_string(),
            label: "Remote".to_string(),
            full_ref: None,
            is_current: false,
            is_tag: false,
            is_head: false,
            children: build_nested_ref_nodes("remote", &remote_refs, false),
        });
    }
    if !tag_refs.is_empty() {
        roots.push(RefTreeNode {
            id: "group:tags".to_string(),
            label: "Tags".to_string(),
            full_ref: None,
            is_current: false,
            is_tag: true,
            is_head: false,
            children: build_nested_ref_nodes("tags", &tag_refs, true),
        });
    }

    roots
}

#[derive(Default)]
struct RefDirBuilder {
    dirs: BTreeMap<String, RefDirBuilder>,
    leaves: Vec<(String, String, bool, bool)>,
}

impl RefDirBuilder {
    fn insert(&mut self, parts: &[&str], full_name: &str, current: bool, is_tag: bool) {
        if parts.len() <= 1 {
            let label = parts.first().copied().unwrap_or(full_name).to_string();
            self.leaves
                .push((label, full_name.to_string(), current, is_tag));
        } else {
            let child = self.dirs.entry(parts[0].to_string()).or_default();
            child.insert(&parts[1..], full_name, current, is_tag);
        }
    }

    fn into_nodes(self, prefix: &str) -> Vec<RefTreeNode> {
        let mut nodes = Vec::new();
        for (dir_name, builder) in self.dirs {
            let id = format!("{prefix}/{dir_name}");
            let children = builder.into_nodes(&id);
            nodes.push(RefTreeNode {
                id,
                label: dir_name,
                full_ref: None,
                is_current: false,
                is_tag: false,
                is_head: false,
                children,
            });
        }
        for (label, full_name, current, is_tag) in self.leaves {
            nodes.push(RefTreeNode {
                id: format!("{prefix}:{full_name}"),
                label,
                full_ref: Some(full_name),
                is_current: current,
                is_tag,
                is_head: false,
                children: Vec::new(),
            });
        }
        nodes
    }
}

fn build_nested_ref_nodes(prefix: &str, refs: &[&GitRef], is_tag: bool) -> Vec<RefTreeNode> {
    let mut root = RefDirBuilder::default();
    for r in refs {
        let parts: Vec<&str> = r.name.split('/').collect();
        root.insert(&parts, &r.full_name, r.current, is_tag);
    }
    root.into_nodes(prefix)
}

#[derive(Default)]
struct FileTreeBuilder {
    dirs: BTreeMap<String, FileTreeBuilder>,
    files: Vec<(String, String, String)>,
}

impl FileTreeBuilder {
    fn insert(&mut self, parts: &[&str], full_path: &str, status: &str) {
        if parts.len() <= 1 {
            let name = parts.first().copied().unwrap_or(full_path).to_string();
            self.files
                .push((name, full_path.to_string(), status.to_string()));
        } else {
            let child = self.dirs.entry(parts[0].to_string()).or_default();
            child.insert(&parts[1..], full_path, status);
        }
    }

    fn into_nodes(self, prefix: &str) -> (Vec<ChangedFileTreeNode>, usize) {
        let mut nodes = Vec::new();
        let mut total_count = 0;

        for (dir_name, builder) in self.dirs {
            let path = if prefix.is_empty() {
                dir_name.clone()
            } else {
                format!("{prefix}/{dir_name}")
            };
            let (children, count) = builder.into_nodes(&path);
            total_count += count;
            nodes.push(ChangedFileTreeNode {
                path,
                name: dir_name,
                is_dir: true,
                file_count: count,
                status: None,
                children,
            });
        }

        let mut files = self.files;
        files.sort_by_key(|a| a.0.to_lowercase());
        for (name, full_path, status) in files {
            total_count += 1;
            nodes.push(ChangedFileTreeNode {
                path: full_path,
                name,
                is_dir: false,
                file_count: 1,
                status: Some(status),
                children: Vec::new(),
            });
        }

        (nodes, total_count)
    }
}

pub fn build_changed_file_tree(files: &[ChangedFile]) -> Vec<ChangedFileTreeNode> {
    let mut builder = FileTreeBuilder::default();
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        builder.insert(&parts, &file.path, &file.status);
    }
    builder.into_nodes("").0
}

pub fn parse_commit_body(body: &str) -> ParsedCommitBody {
    let mut prose_lines = Vec::new();
    let mut structured_fields = Vec::new();
    let mut co_authors = Vec::new();

    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Co-authored-by:") {
            let author = rest.trim();
            if !author.is_empty() {
                co_authors.push(author.to_string());
            }
            continue;
        }
        if let Some((key, value)) = parse_bracket_field(trimmed) {
            structured_fields.push((key, value));
            continue;
        }
        prose_lines.push(line);
    }

    ParsedCommitBody {
        prose: prose_lines.join("\n").trim().to_string(),
        structured_fields,
        co_authors,
    }
}

fn parse_bracket_field(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix('[')?;
    let (key, after_key) = rest.split_once("]:")?;
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    let val = after_key.trim();
    let clean_val = val
        .strip_prefix('{')
        .and_then(|v| v.strip_suffix('}'))
        .unwrap_or(val)
        .trim();
    Some((key.to_string(), clean_val.to_string()))
}

fn git_output<const N: usize>(path: &Path, args: [&str; N]) -> Result<String, String> {
    let args = args.map(str::to_string);
    git_output_owned(path, &args)
}

fn git_output_owned(path: &Path, args: &[String]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .output()
        .map_err(|error| format!("运行 Git 命令失败：{error}"))?;
    output_string(output)
}

fn output_string(output: Output) -> Result<String, String> {
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!("Git 命令执行失败：{}", stderr.trim()))
}

fn parse_refs(output: &str) -> Vec<GitRef> {
    output
        .lines()
        .filter_map(|line| {
            let (full_name, head) = line.split_once('\t')?;
            let (kind, name) = if let Some(name) = full_name.strip_prefix("refs/heads/") {
                ("local", name)
            } else if let Some(name) = full_name.strip_prefix("refs/remotes/") {
                ("remote", name)
            } else {
                ("tag", full_name.strip_prefix("refs/tags/")?)
            };
            Some(GitRef {
                name: name.to_string(),
                full_name: full_name.to_string(),
                kind: kind.to_string(),
                current: head == "*",
            })
        })
        .collect()
}

fn parse_commit_line(line: &str) -> Option<GitCommit> {
    let fields = line.splitn(8, '\0').collect::<Vec<_>>();
    if fields.len() != 8 {
        return None;
    }
    Some(GitCommit {
        hash: fields[0].to_string(),
        parents: fields[1].split_whitespace().map(str::to_string).collect(),
        author: fields[2].to_string(),
        author_email: fields[3].to_string(),
        authored: fields[4].to_string(),
        relative_time: fields[5].to_string(),
        subject: fields[6].to_string(),
        refs: fields[7]
            .split(", ")
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

fn parse_changed_files(output: &str) -> Result<Vec<ChangedFile>, String> {
    let fields = output
        .split('\0')
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    let mut files = Vec::new();
    let mut index = 0;
    while index < fields.len() {
        let status = fields[index];
        index += 1;
        if index >= fields.len() {
            return Err("Git 变更文件响应无效".to_string());
        }
        let path = fields[index];
        index += 1;
        if status.starts_with('R') || status.starts_with('C') {
            if index >= fields.len() {
                return Err("Git 重命名响应无效".to_string());
            }
            let old_path = path.to_string();
            let new_path = fields[index].to_string();
            index += 1;
            files.push(ChangedFile {
                path: new_path,
                old_path: Some(old_path),
                status: status.to_string(),
            });
            continue;
        }
        files.push(ChangedFile {
            path: path.to_string(),
            old_path: None,
            status: status.to_string(),
        });
    }
    Ok(files)
}

fn valid_hash(hash: &str) -> bool {
    (7..=64).contains(&hash.len()) && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{
        ChangedFile, build_changed_file_tree, build_ref_tree, commit_detail, commits, file_diff,
        inspect, parse_changed_files, parse_commit_body, parse_commit_line, parse_refs, Repository,
    };

    struct TestRepository(PathBuf);

    impl Drop for TestRepository {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn run_git(path: &PathBuf, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()
            .expect("Git should be available");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn parses_local_remote_and_tag_refs_into_vertical_tree() {
        let refs = parse_refs(
            "refs/heads/main\t*\nrefs/heads/feat/ui\t\nrefs/remotes/origin/main\t\nrefs/tags/v1.0\t\n",
        );
        let repo = Repository {
            root: PathBuf::from("/tmp"),
            branch: "main".to_string(),
            refs,
        };
        let tree = build_ref_tree(&repo);
        assert_eq!(tree[0].label, "HEAD (main)");
        assert_eq!(tree[1].label, "Local");
        assert_eq!(tree[1].children.len(), 2); // feat/ folder + main leaf
        assert_eq!(tree[2].label, "Remote");
        assert_eq!(tree[3].label, "Tags");
    }

    #[test]
    fn builds_changed_file_tree_with_directory_counts() {
        let files = vec![
            ChangedFile {
                path: "src/ui/sidebar.rs".to_string(),
                old_path: None,
                status: "M".to_string(),
            },
            ChangedFile {
                path: "src/ui/git_view.rs".to_string(),
                old_path: None,
                status: "A".to_string(),
            },
            ChangedFile {
                path: "Cargo.toml".to_string(),
                old_path: None,
                status: "M".to_string(),
            },
        ];
        let tree = build_changed_file_tree(&files);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].name, "src");
        assert!(tree[0].is_dir);
        assert_eq!(tree[0].file_count, 2);
        assert_eq!(tree[0].children[0].name, "ui");
        assert_eq!(tree[0].children[0].file_count, 2);
        assert_eq!(tree[1].name, "Cargo.toml");
    }

    #[test]
    fn parses_structured_commit_body_fields_and_co_authors() {
        let body = "1. 重构侧边栏\n2. 补齐三栏 Git\n\n[Risk]:{低}\n[Dependence]:{NA}\n[TestCase]:{cargo test}\n\nCo-authored-by: Copilot <bot@example.com>";
        let parsed = parse_commit_body(body);
        assert!(parsed.prose.contains("1. 重构侧边栏"));
        assert_eq!(parsed.structured_fields.len(), 3);
        assert_eq!(parsed.structured_fields[0], ("Risk".into(), "低".into()));
        assert_eq!(parsed.co_authors, vec!["Copilot <bot@example.com>"]);
    }

    #[test]
    fn parses_commit_fields_and_decorations() {
        let commit = parse_commit_line(
            "abc1234\x00parent1 parent2\x00Ada\x00ada@example.com\x002026-01-01\x002 hours ago\x00Add feature\x00HEAD -> main, tag: v1",
        )
        .expect("commit should parse");
        assert_eq!(commit.hash, "abc1234");
        assert_eq!(commit.author_email, "ada@example.com");
        assert_eq!(commit.relative_time, "2 hours ago");
        assert_eq!(commit.parents.len(), 2);
        assert_eq!(commit.refs, ["HEAD -> main", "tag: v1"]);
    }

    #[test]
    fn parses_renamed_paths() {
        let files = parse_changed_files("R100\0old.txt\0new.txt\0M\0readme.md\0")
            .expect("changed files should parse");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].old_path.as_deref(), Some("old.txt"));
        assert_eq!(files[0].path, "new.txt");
        assert_eq!(files[1].status, "M");
    }

    #[test]
    fn reads_repository_history_and_file_diff() {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be valid")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("fun-copilot-cli-git-{}-{suffix}", std::process::id()));
        fs::create_dir_all(&path).expect("test repository directory should be created");
        let _repository = TestRepository(path.clone());

        run_git(&path, &["init", "-q"]);
        run_git(&path, &["config", "user.name", "Wave Native Test"]);
        run_git(
            &path,
            &["config", "user.email", "fun-copilot-cli@example.invalid"],
        );
        fs::write(path.join("note.txt"), "before\n").expect("test file should be written");
        run_git(&path, &["add", "note.txt"]);
        run_git(&path, &["commit", "-m", "Add note"]);
        fs::write(path.join("note.txt"), "after\n").expect("test file should be updated");
        run_git(&path, &["commit", "-am", "Update note"]);

        let repository = inspect(&path).expect("repository should be inspected");
        let history =
            commits(&repository.root, None, "Update note").expect("history should be loaded");
        assert_eq!(history.len(), 1);
        let detail = commit_detail(&repository.root, &history[0].hash)
            .expect("commit details should be loaded");
        assert_eq!(detail.files[0].path, "note.txt");
        let diff = file_diff(&repository.root, &history[0].hash, "note.txt")
            .expect("file diff should be loaded");
        assert!(diff.contains("-before"));
        assert!(diff.contains("+after"));

        // Reject option-like refs to prevent argument injection
        assert!(commits(&repository.root, Some("--exec=echo"), "").is_err());
        assert!(!super::valid_ref("-n"));
        assert!(!super::valid_ref("main --all"));
        assert!(super::valid_ref("refs/heads/main"));

        // Ensure non-ASCII (CJK) filenames are returned unquoted by working_tree_status
        fs::write(path.join("中文笔记.md"), "hello\n").expect("cjk file should be written");
        let status = super::working_tree_status(&repository.root);
        assert_eq!(status.get("中文笔记.md").map(String::as_str), Some("U"));

        // Local changes separates tracked modifications and unversioned files, and builds working-tree diffs
        fs::write(path.join("note.txt"), "after\nmodified line\n")
            .expect("tracked file should be modified");
        let changes = super::local_changes(&repository.root);
        assert_eq!(changes.tracked.len(), 1);
        assert_eq!(changes.tracked[0].path, "note.txt");
        assert_eq!(changes.tracked[0].status, "M");
        assert_eq!(changes.unversioned.len(), 1);
        assert_eq!(changes.unversioned[0].path, "中文笔记.md");
        assert_eq!(changes.unversioned[0].status, "U");

        let wt_tracked =
            super::working_tree_file_diff(&repository.root, "note.txt", "M", false, true);
        assert!(wt_tracked.is_working_tree);
        assert_eq!(wt_tracked.added_count, 1);
        assert!(wt_tracked.rows.iter().any(|r| r.right_text == "modified line"));

        let wt_unv =
            super::working_tree_file_diff(&repository.root, "中文笔记.md", "U", true, true);
        assert!(wt_unv.is_working_tree);
        assert_eq!(wt_unv.added_count, 1);
        assert_eq!(wt_unv.rows[0].kind, super::DiffLineKind::Added);
        assert_eq!(wt_unv.rows[0].right_text, "hello");

        // In-memory search filtering preserves detail when selected commit remains matched
        let mut cache = super::ProjectGitCache::load_for_dir(&repository.root);
        assert_eq!(cache.commits.len(), 2);
        let initial_selected = cache.selected_commit.clone();
        cache.query = "Update note".to_string();
        cache.apply_search_filter();
        assert_eq!(cache.commits.len(), 1);
        assert_eq!(cache.selected_commit, initial_selected);
        assert!(cache.detail.is_some());
        cache.query = "nonexistent-commit-xyz".to_string();
        cache.apply_search_filter();
        assert!(cache.commits.is_empty());
        assert!(cache.detail.is_none());
    }

    #[test]
    fn parses_side_by_side_diff_and_inline_highlights() {
        let diff = "\
diff --git a/SpeechContracts.kt b/SpeechContracts.kt
index 1111111..2222222 100644
--- a/SpeechContracts.kt
+++ b/SpeechContracts.kt
@@ -10,4 +10,5 @@ interface SpeechContracts {
     val keep: String
-    val timeoutMs = 1000
+    val timeoutMs = 1500
+    val extraFlag = true
     val end: Int
";
        let (rows, added, removed) = super::parse_unified_diff_side_by_side(diff);
        assert_eq!(added, 2);
        assert_eq!(removed, 1);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].kind, super::DiffLineKind::HunkHeader);
        assert_eq!(rows[1].kind, super::DiffLineKind::Context);
        assert_eq!(rows[1].left_num, Some(10));
        assert_eq!(rows[1].right_num, Some(10));
        assert_eq!(rows[2].kind, super::DiffLineKind::Modified);
        assert_eq!(rows[2].left_num, Some(11));
        assert_eq!(rows[2].right_num, Some(11));
        assert_eq!(rows[3].kind, super::DiffLineKind::Added);
        assert_eq!(rows[3].left_num, None);
        assert_eq!(rows[3].right_num, Some(12));
        assert_eq!(rows[4].kind, super::DiffLineKind::Context);
        assert_eq!(rows[4].left_num, Some(12));
        assert_eq!(rows[4].right_num, Some(13));

        let ((ls, le), (rs, re)) =
            super::inline_diff_spans("    val 阈值 = 1000", "    val 阈值 = 1500");
        assert_eq!(&"    val 阈值 = 1000"[ls..le], "0");
        assert_eq!(&"    val 阈值 = 1500"[rs..re], "5");
    }
}
