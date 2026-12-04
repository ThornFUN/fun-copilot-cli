use std::path::Path;

use egui::text::LayoutJob;
use egui::{Color32, FontId, TextFormat};

use crate::model::ThemeMode;
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    Kotlin,
    Java,
    JavaScript,
    Python,
    Json,
    Yaml,
    Toml,
    Shell,
    Sql,
    Markup,
    Css,
    CStyle,
    Plain,
}

impl Language {
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        Self::from_tag(&ext)
    }

    pub fn from_tag(tag: &str) -> Self {
        match tag.trim().to_ascii_lowercase().as_str() {
            "rs" | "rust" => Self::Rust,
            "kt" | "kts" | "kotlin" => Self::Kotlin,
            "java" => Self::Java,
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "javascript" | "typescript" => {
                Self::JavaScript
            }
            "py" | "python" => Self::Python,
            "json" | "jsonc" => Self::Json,
            "yml" | "yaml" => Self::Yaml,
            "toml" => Self::Toml,
            "sh" | "bash" | "zsh" | "shell" => Self::Shell,
            "sql" => Self::Sql,
            "html" | "htm" | "xml" | "svg" => Self::Markup,
            "css" | "scss" | "less" => Self::Css,
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "go" | "swift" => Self::CStyle,
            _ => Self::Plain,
        }
    }

    fn line_comment_prefix(self) -> Option<&'static str> {
        match self {
            Self::Rust
            | Self::Kotlin
            | Self::Java
            | Self::JavaScript
            | Self::Css
            | Self::CStyle => Some("//"),
            Self::Python | Self::Yaml | Self::Toml | Self::Shell => Some("#"),
            Self::Sql => Some("--"),
            Self::Json | Self::Markup | Self::Plain => None,
        }
    }

    fn is_keyword(self, word: &str) -> bool {
        match self {
            Self::Rust => matches!(
                word,
                "as" | "async"
                    | "await"
                    | "break"
                    | "const"
                    | "continue"
                    | "crate"
                    | "dyn"
                    | "else"
                    | "enum"
                    | "extern"
                    | "false"
                    | "fn"
                    | "for"
                    | "if"
                    | "impl"
                    | "in"
                    | "let"
                    | "loop"
                    | "match"
                    | "mod"
                    | "move"
                    | "mut"
                    | "pub"
                    | "ref"
                    | "return"
                    | "self"
                    | "Self"
                    | "static"
                    | "struct"
                    | "super"
                    | "trait"
                    | "true"
                    | "type"
                    | "unsafe"
                    | "use"
                    | "where"
                    | "while"
            ),
            Self::Kotlin => matches!(
                word,
                "as" | "break"
                    | "class"
                    | "companion"
                    | "const"
                    | "continue"
                    | "data"
                    | "do"
                    | "else"
                    | "enum"
                    | "false"
                    | "for"
                    | "fun"
                    | "if"
                    | "import"
                    | "in"
                    | "init"
                    | "interface"
                    | "internal"
                    | "is"
                    | "lateinit"
                    | "null"
                    | "object"
                    | "open"
                    | "override"
                    | "package"
                    | "private"
                    | "protected"
                    | "public"
                    | "return"
                    | "sealed"
                    | "super"
                    | "suspend"
                    | "this"
                    | "throw"
                    | "true"
                    | "try"
                    | "val"
                    | "var"
                    | "when"
                    | "while"
            ),
            Self::Java => matches!(
                word,
                "abstract"
                    | "boolean"
                    | "break"
                    | "byte"
                    | "case"
                    | "catch"
                    | "char"
                    | "class"
                    | "continue"
                    | "default"
                    | "do"
                    | "double"
                    | "else"
                    | "enum"
                    | "extends"
                    | "false"
                    | "final"
                    | "finally"
                    | "float"
                    | "for"
                    | "if"
                    | "implements"
                    | "import"
                    | "instanceof"
                    | "int"
                    | "interface"
                    | "long"
                    | "new"
                    | "null"
                    | "package"
                    | "private"
                    | "protected"
                    | "public"
                    | "return"
                    | "short"
                    | "static"
                    | "super"
                    | "switch"
                    | "this"
                    | "throw"
                    | "throws"
                    | "true"
                    | "try"
                    | "void"
                    | "while"
            ),
            Self::JavaScript => matches!(
                word,
                "as" | "async"
                    | "await"
                    | "break"
                    | "case"
                    | "catch"
                    | "class"
                    | "const"
                    | "continue"
                    | "default"
                    | "delete"
                    | "do"
                    | "else"
                    | "enum"
                    | "export"
                    | "extends"
                    | "false"
                    | "finally"
                    | "for"
                    | "from"
                    | "function"
                    | "if"
                    | "implements"
                    | "import"
                    | "in"
                    | "instanceof"
                    | "interface"
                    | "let"
                    | "new"
                    | "null"
                    | "of"
                    | "private"
                    | "protected"
                    | "public"
                    | "readonly"
                    | "return"
                    | "static"
                    | "super"
                    | "switch"
                    | "this"
                    | "throw"
                    | "true"
                    | "try"
                    | "type"
                    | "typeof"
                    | "undefined"
                    | "var"
                    | "void"
                    | "while"
                    | "yield"
            ),
            Self::Python => matches!(
                word,
                "and" | "as"
                    | "assert"
                    | "async"
                    | "await"
                    | "break"
                    | "class"
                    | "continue"
                    | "def"
                    | "del"
                    | "elif"
                    | "else"
                    | "except"
                    | "False"
                    | "finally"
                    | "for"
                    | "from"
                    | "global"
                    | "if"
                    | "import"
                    | "in"
                    | "is"
                    | "lambda"
                    | "None"
                    | "nonlocal"
                    | "not"
                    | "or"
                    | "pass"
                    | "raise"
                    | "return"
                    | "True"
                    | "try"
                    | "while"
                    | "with"
                    | "yield"
            ),
            Self::Json | Self::Yaml | Self::Toml => {
                matches!(word, "true" | "false" | "null" | "yes" | "no")
            }
            Self::Shell => matches!(
                word,
                "if" | "then"
                    | "else"
                    | "elif"
                    | "fi"
                    | "for"
                    | "in"
                    | "do"
                    | "done"
                    | "while"
                    | "case"
                    | "esac"
                    | "function"
                    | "local"
                    | "export"
                    | "return"
                    | "exit"
                    | "echo"
                    | "set"
                    | "unset"
            ),
            Self::Sql => matches!(
                word.to_ascii_uppercase().as_str(),
                "SELECT"
                    | "FROM"
                    | "WHERE"
                    | "JOIN"
                    | "LEFT"
                    | "RIGHT"
                    | "INNER"
                    | "OUTER"
                    | "ON"
                    | "AS"
                    | "AND"
                    | "OR"
                    | "NOT"
                    | "IN"
                    | "IS"
                    | "NULL"
                    | "ORDER"
                    | "BY"
                    | "GROUP"
                    | "HAVING"
                    | "LIMIT"
                    | "INSERT"
                    | "INTO"
                    | "VALUES"
                    | "UPDATE"
                    | "SET"
                    | "DELETE"
                    | "CREATE"
                    | "TABLE"
                    | "DROP"
                    | "ALTER"
                    | "DISTINCT"
                    | "UNION"
                    | "DESC"
                    | "ASC"
            ),
            Self::CStyle => matches!(
                word,
                "auto" | "bool"
                    | "break"
                    | "case"
                    | "chan"
                    | "char"
                    | "class"
                    | "const"
                    | "continue"
                    | "default"
                    | "defer"
                    | "do"
                    | "double"
                    | "else"
                    | "enum"
                    | "extern"
                    | "false"
                    | "float"
                    | "for"
                    | "func"
                    | "go"
                    | "guard"
                    | "if"
                    | "import"
                    | "int"
                    | "interface"
                    | "let"
                    | "long"
                    | "map"
                    | "namespace"
                    | "nil"
                    | "nullptr"
                    | "package"
                    | "private"
                    | "public"
                    | "range"
                    | "return"
                    | "select"
                    | "short"
                    | "signed"
                    | "sizeof"
                    | "static"
                    | "struct"
                    | "switch"
                    | "template"
                    | "true"
                    | "type"
                    | "typedef"
                    | "typename"
                    | "unsigned"
                    | "using"
                    | "var"
                    | "virtual"
                    | "void"
                    | "while"
            ),
            Self::Markup | Self::Css | Self::Plain => false,
        }
    }
}

struct HighlightColors {
    plain: Color32,
    keyword: Color32,
    string: Color32,
    comment: Color32,
    number: Color32,
    type_name: Color32,
    key: Color32,
    search_bg: Color32,
}

impl HighlightColors {
    fn current() -> Self {
        match theme::current_mode() {
            ThemeMode::Dark => Self {
                plain: Color32::from_rgb(220, 224, 232),
                keyword: Color32::from_rgb(198, 120, 221),
                string: Color32::from_rgb(152, 195, 121),
                comment: Color32::from_rgb(112, 122, 138),
                number: Color32::from_rgb(209, 154, 102),
                type_name: Color32::from_rgb(97, 175, 239),
                key: Color32::from_rgb(224, 108, 117),
                search_bg: Color32::from_rgb(120, 92, 24),
            },
            ThemeMode::Light => Self {
                plain: Color32::from_rgb(36, 41, 47),
                keyword: Color32::from_rgb(130, 50, 180),
                string: Color32::from_rgb(26, 127, 55),
                comment: Color32::from_rgb(110, 119, 129),
                number: Color32::from_rgb(176, 86, 0),
                type_name: Color32::from_rgb(9, 105, 218),
                key: Color32::from_rgb(180, 35, 24),
                search_bg: Color32::from_rgb(255, 235, 130),
            },
        }
    }
}

pub fn highlight_line(
    line: &str,
    lang: Language,
    font: FontId,
    search_query: Option<&str>,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let colors = HighlightColors::current();
    let query_lower = search_query
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(str::to_lowercase);

    if let Some(q) = &query_lower {
        append_with_search_highlights(
            &mut job,
            line,
            lang,
            &font,
            &colors,
            q,
        );
        return job;
    }

    append_highlighted_segment(&mut job, line, lang, &font, &colors, Color32::TRANSPARENT);
    job
}

pub fn highlight_code_block(code: &str, lang_tag: &str, font: FontId) -> LayoutJob {
    let lang = Language::from_tag(lang_tag);
    let colors = HighlightColors::current();
    let mut job = LayoutJob::default();
    for (idx, line) in code.split('\n').enumerate() {
        if idx > 0 {
            job.append(
                "\n",
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: colors.plain,
                    ..Default::default()
                },
            );
        }
        append_highlighted_segment(&mut job, line, lang, &font, &colors, Color32::TRANSPARENT);
    }
    job
}

fn append_with_search_highlights(
    job: &mut LayoutJob,
    line: &str,
    lang: Language,
    font: &FontId,
    colors: &HighlightColors,
    query_lower: &str,
) {
    let line_lower = line.to_lowercase();
    if line_lower.len() != line.len() {
        // Fallback for non-ASCII case folding length changes: highlight whole line plainly
        let bg = if line_lower.contains(query_lower) {
            colors.search_bg
        } else {
            Color32::TRANSPARENT
        };
        append_highlighted_segment(job, line, lang, font, colors, bg);
        return;
    }

    let mut cursor = 0usize;
    while cursor < line.len() {
        if let Some(rel) = line_lower[cursor..].find(query_lower) {
            let match_start = cursor + rel;
            let match_end = match_start + query_lower.len();
            if match_start > cursor {
                append_highlighted_segment(
                    job,
                    &line[cursor..match_start],
                    lang,
                    font,
                    colors,
                    Color32::TRANSPARENT,
                );
            }
            job.append(
                &line[match_start..match_end],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: colors.plain,
                    background: colors.search_bg,
                    ..Default::default()
                },
            );
            cursor = match_end;
        } else {
            append_highlighted_segment(
                job,
                &line[cursor..],
                lang,
                font,
                colors,
                Color32::TRANSPARENT,
            );
            break;
        }
    }
}

fn append_highlighted_segment(
    job: &mut LayoutJob,
    line: &str,
    lang: Language,
    font: &FontId,
    colors: &HighlightColors,
    bg: Color32,
) {
    if lang == Language::Plain || line.is_empty() {
        job.append(
            line,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: colors.plain,
                background: bg,
                ..Default::default()
            },
        );
        return;
    }

    let bytes = line.as_bytes();
    let comment_prefix = lang.line_comment_prefix();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    let flush_plain = |job: &mut LayoutJob, start: usize, end: usize| {
        if end > start {
            job.append(
                &line[start..end],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: colors.plain,
                    background: bg,
                    ..Default::default()
                },
            );
        }
    };

    while i < bytes.len() {
        // Line comment
        if let Some(prefix) = comment_prefix
            && line[i..].starts_with(prefix)
        {
            flush_plain(job, plain_start, i);
            job.append(
                &line[i..],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: colors.comment,
                    background: bg,
                    ..Default::default()
                },
            );
            return;
        }

        let b = bytes[i];

        // Strings ("..." or '...' or `...`)
        if b == b'"' || b == b'\'' || (b == b'`' && lang == Language::JavaScript) {
            // Avoid treating Rust lifetime `'a` as a string literal
            if b == b'\'' && lang == Language::Rust {
                let next_is_char_end = bytes
                    .get(i + 2)
                    .is_some_and(|&c| c == b'\'')
                    || (bytes.get(i + 1) == Some(&b'\\')
                        && bytes.get(i + 3).is_some_and(|&c| c == b'\''));
                if !next_is_char_end {
                    i += 1;
                    continue;
                }
            }
            flush_plain(job, plain_start, i);
            let quote = b;
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            // In JSON, `"key":` gets key color
            let after_ws = line[i..].trim_start();
            let color = if lang == Language::Json && after_ws.starts_with(':') {
                colors.key
            } else {
                colors.string
            };
            job.append(
                &line[start..i],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color,
                    background: bg,
                    ..Default::default()
                },
            );
            plain_start = i;
            continue;
        }

        // Numbers
        if b.is_ascii_digit()
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
        {
            flush_plain(job, plain_start, i);
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            job.append(
                &line[start..i],
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: colors.number,
                    background: bg,
                    ..Default::default()
                },
            );
            plain_start = i;
            continue;
        }

        // Identifiers / keywords / types / YAML/TOML keys
        if b.is_ascii_alphabetic() || b == b'_' || (b == b'@' && matches!(lang, Language::Kotlin | Language::Java | Language::Python)) {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
            {
                if bytes[i] == b'-' && !matches!(lang, Language::Yaml | Language::Toml | Language::Css | Language::Markup) {
                    break;
                }
                i += 1;
            }
            let word = &line[start..i];
            let token_color = if word.starts_with('@') {
                Some(colors.type_name)
            } else if lang.is_keyword(word) {
                Some(colors.keyword)
            } else if matches!(lang, Language::Yaml | Language::Toml)
                && line[i..].trim_start().starts_with([':', '='])
            {
                Some(colors.key)
            } else if word
                .as_bytes()
                .first()
                .is_some_and(|c| c.is_ascii_uppercase())
                && word.chars().any(|c| c.is_ascii_lowercase())
                && !matches!(lang, Language::Sql | Language::Shell)
            {
                Some(colors.type_name)
            } else {
                None
            };

            if let Some(color) = token_color {
                flush_plain(job, plain_start, start);
                job.append(
                    word,
                    0.0,
                    TextFormat {
                        font_id: font.clone(),
                        color,
                        background: bg,
                        ..Default::default()
                    },
                );
                plain_start = i;
            }
            continue;
        }

        // Advance by UTF-8 char
        let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    flush_plain(job, plain_start, bytes.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_keywords_strings_comments_and_search() {
        let job = highlight_line(
            "let x = \"hello\"; // comment 42",
            Language::Rust,
            FontId::monospace(13.0),
            None,
        );
        assert!(job.sections.len() >= 4);
        assert_eq!(job.text, "let x = \"hello\"; // comment 42");

        let search_job = highlight_line(
            "fn main() { println!(\"hello\"); }",
            Language::Rust,
            FontId::monospace(13.0),
            Some("hello"),
        );
        assert!(
            search_job
                .sections
                .iter()
                .any(|s| s.format.background != Color32::TRANSPARENT)
        );
    }
}
