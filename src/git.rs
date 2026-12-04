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

#[derive(Default)]
pub struct ProjectGitCache {
    pub repository: Option<Repository>,
    pub ref_tree: Vec<RefTreeNode>,
    pub collapsed_ref_nodes: HashSet<String>,
    pub collapsed_file_dirs: HashSet<String>,
    pub selected_ref: Option<String>,
    pub query: String,
    all_commits: Vec<GitCommit>,
    pub commits: Vec<GitCommit>,
    pub selected_commit: Option<String>,
    pub detail: Option<CommitDetail>,
    pub selected_file: Option<String>,
    pub diff: String,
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
                self.error = Some(err);
            }
        }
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
            hash.to_string(),
            "--".to_string(),
            file_path.to_string(),
        ],
    )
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
}
