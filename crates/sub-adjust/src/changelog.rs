//! 更新历史：仓库根目录的 `CHANGELOG.md`，编译时嵌入程序，不联网也能查看。
//!
//! 格式：每个版本一节，标题为 `## vX.Y.Z - 发布日期`（日期可省略），其下是这一版的更新说明（Markdown，
//! 小节标题从 `###` 开始）。第一个版本标题之前的内容（文件标题、说明注释）忽略。
//!
//! 这个文件只依赖标准库和 semver，`release-tool` 也直接引用它来生成、检查 `CHANGELOG.md` 的条目。

/// 嵌入程序的更新历史。
pub const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

/// 一个版本的更新说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub version: semver::Version,
    /// 发布日期（`YYYY-MM-DD`），标题里没有写时为 `None`。
    pub date: Option<String>,
    /// 更新说明（Markdown），去掉了首尾空行。
    pub notes: String,
}

/// 解析更新历史，按版本从新到旧排列。版本号无法解析的小节跳过，同一版本出现多次时保留第一个。
pub fn parse(text: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut current: Option<(semver::Version, Option<String>, Vec<&str>)> = None;
    let mut in_code = false;
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        }
        let heading = if in_code { None } else { line.strip_prefix("## ") };
        let Some(heading) = heading else {
            if let Some((_, _, lines)) = &mut current {
                lines.push(line);
            }
            continue;
        };
        if let Some(entry) = current.take() {
            push_entry(&mut entries, entry);
        }
        current = parse_heading(heading).map(|(version, date)| (version, date, Vec::new()));
    }
    if let Some(entry) = current {
        push_entry(&mut entries, entry);
    }
    entries.sort_by(|a, b| b.version.cmp(&a.version));
    entries
}

fn push_entry(entries: &mut Vec<Entry>, (version, date, lines): (semver::Version, Option<String>, Vec<&str>)) {
    if entries.iter().any(|e| e.version == version) {
        return;
    }
    entries.push(Entry {
        version,
        date,
        notes: lines.join("\n").trim_matches('\n').trim_end().to_owned(),
    });
}

/// `v2.4.0 - 2026-12-30` → (2.4.0, Some("2026-12-30"))；`2.4.0` → (2.4.0, None)。
fn parse_heading(heading: &str) -> Option<(semver::Version, Option<String>)> {
    let heading = heading.trim();
    let (version, rest) = heading.split_once(char::is_whitespace).unwrap_or((heading, ""));
    let version = semver::Version::parse(version.trim_start_matches('v')).ok()?;
    let date = rest.trim().trim_start_matches('-').trim();
    Some((version, (!date.is_empty()).then(|| date.to_owned())))
}

/// 版本在列表中的位置（`version` 可带 `v` 前缀）。
pub fn position(entries: &[Entry], version: &str) -> Option<usize> {
    let version = semver::Version::parse(version.trim().trim_start_matches('v')).ok()?;
    entries.iter().position(|e| e.version == version)
}

/// 版本小节的标题行。
pub fn heading(version: &semver::Version, date: Option<&str>) -> String {
    match date {
        Some(date) => format!("## v{version} - {date}"),
        None => format!("## v{version}"),
    }
}

/// 发布说明 → 更新历史中的正文：标题降一级（`##` → `###`），代码块内不动。
pub fn demote_headings(notes: &str) -> String {
    let mut in_code = false;
    notes
        .lines()
        .map(|line| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.trim_start().starts_with("```") {
                in_code = !in_code;
            }
            if !in_code && line.starts_with('#') && line.trim_start_matches('#').starts_with(' ') {
                format!("#{line}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 比较更新说明时忽略的差异：行尾空白、连续空行、首尾空行。
pub fn normalize(notes: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in notes.lines().map(str::trim_end) {
        if line.is_empty() && out.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        out.push(line);
    }
    while out.last() == Some(&"") {
        out.pop();
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Changelog\n\n<!-- note -->\n\n## v1.10.0 - 2026-01-02\n\n### Features\n\n- a\n\n\
                          ```\n## not a heading\n```\n\n## v1.9.1\n\n- b\r\n\n## Notes (not a version)\n\n- dropped\n\n\
                          ## v1.2.0 - 2024-10-19\n- c\n";

    fn versions(entries: &[Entry]) -> Vec<String> {
        entries.iter().map(|e| e.version.to_string()).collect()
    }

    #[test]
    fn parses_entries_and_ignores_preamble() {
        let entries = parse(SAMPLE);
        assert_eq!(versions(&entries), ["1.10.0", "1.9.1", "1.2.0"]);
        assert_eq!(entries[0].date.as_deref(), Some("2026-01-02"));
        assert_eq!(entries[0].notes, "### Features\n\n- a\n\n```\n## not a heading\n```");
        assert_eq!(entries[1].date, None);
        assert_eq!(entries[1].notes, "- b", "CRLF、非版本小节都不进入正文");
        assert_eq!(entries[2].notes, "- c");
    }

    #[test]
    fn sorts_by_semver_not_text() {
        let text = "## v2.0.0\n- a\n## v10.0.0\n- b\n## v2.10.0\n- c\n## v2.9.0\n- d\n## v2.10.0\n- dup\n";
        let entries = parse(text);
        assert_eq!(versions(&entries), ["10.0.0", "2.10.0", "2.9.0", "2.0.0"]);
        assert_eq!(entries[1].notes, "- c", "重复的版本保留第一个");
    }

    #[test]
    fn finds_current_version() {
        let entries = parse(SAMPLE);
        assert_eq!(position(&entries, "1.9.1"), Some(1));
        assert_eq!(position(&entries, "v1.10.0"), Some(0));
        assert_eq!(position(&entries, "3.0.0"), None);
        assert_eq!(position(&entries, "not-a-version"), None);
    }

    #[test]
    fn embedded_changelog_has_current_version_on_top() {
        let entries = parse(CHANGELOG);
        assert_eq!(
            position(&entries, env!("CARGO_PKG_VERSION")),
            Some(0),
            "CHANGELOG.md 最上面应是当前版本 {} 的更新说明（用 dev/changelog-from-pr.sh 生成）",
            env!("CARGO_PKG_VERSION")
        );
        assert!(entries.len() >= 13, "包含 2.4.0 及之前的全部版本");
        assert!(entries.iter().all(|e| !e.notes.is_empty() && e.date.is_some()));
        assert!(!CHANGELOG.contains("claude.ai"), "no session links");
        assert!(!CHANGELOG.contains("Generated with"), "no attribution line");
    }

    #[test]
    fn demotes_headings_outside_code() {
        let notes = "## Features\n\n### Details\n- `#1`\n#not-a-heading\n```\n## code\n```";
        assert_eq!(
            demote_headings(notes),
            "### Features\n\n#### Details\n- `#1`\n#not-a-heading\n```\n## code\n```"
        );
    }

    #[test]
    fn heading_round_trips() {
        let v = semver::Version::new(2, 5, 0);
        let text = format!("{}\n\n- a\n", heading(&v, Some("2027-01-01")));
        let entries = parse(&text);
        assert_eq!(entries[0].version, v);
        assert_eq!(entries[0].date.as_deref(), Some("2027-01-01"));
        assert_eq!(heading(&v, None), "## v2.5.0");
    }

    #[test]
    fn normalize_ignores_blank_line_noise() {
        assert_eq!(normalize("\n\n- a  \n\n\n- b\n\n"), "- a\n\n- b");
    }
}
