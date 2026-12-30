//! 发布辅助工具（只在 CI 中使用，不随程序发布）。
//!
//! - `release-tool keygen`：生成 Ed25519 密钥对，输出私钥（PKCS#8，base64）与公钥（base64）。
//! - `release-tool manifest <版本号> <目录> [更新说明.md]`：根据目录中的 `sub-adjust_<版本号>_update_<平台>.tar.gz`
//!   生成 `latest.json`，并用环境变量 `UPDATE_SIGNING_KEY` 中的私钥签名得到 `latest.json.sig`。
//!   更新说明（发布说明）一并写入并签名，程序在"有新版本"和"已更新"的提示中显示。
//!   私钥对应的公钥必须与程序内置的公钥一致，否则拒绝签名（避免发布用户无法验证的更新）。
//!   可选的字体目录（`release-tool manifest <版本号> <目录> <更新说明.md> <字体目录>`）中的字体写入 `fonts`，
//!   键为文件名去掉扩展名，文件放在 updates 分支的 `fonts/` 下，系统缺少中文字体时由程序按需下载。
//! - `release-tool changelog <版本号> <更新说明.md> [CHANGELOG.md]`：把更新说明（发布 PR 描述中给用户看的部分，
//!   与写进 `latest.json` 的相同）作为这个版本的条目写到 `CHANGELOG.md` 顶部；已有这个版本的条目时替换它。
//! - `release-tool changelog-check <版本号> <更新说明.md> [CHANGELOG.md]`：检查 `CHANGELOG.md` 最上面是这个版本，
//!   且内容与更新说明一致（CI 对发布 PR 运行）。

use std::fs;
use std::path::Path;

use anyhow::{Context as _, bail, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair as _};

const PUBLIC_KEY: &str = include_str!("../../sub-adjust/src/update/public_key.txt");

// 与程序共用 CHANGELOG.md 的解析，保证生成的条目程序能读出来
#[allow(dead_code)]
#[path = "../../sub-adjust/src/changelog.rs"]
mod changelog;

const CHANGELOG_FILE: &str = "CHANGELOG.md";

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["keygen"] => keygen(),
        ["manifest", version, dir] => manifest(version, Path::new(dir), "", None),
        ["manifest", version, dir, notes, rest @ ..] if rest.len() <= 1 => {
            let text = fs::read_to_string(notes).with_context(|| format!("无法读取更新说明 {notes}"))?;
            manifest(
                version,
                Path::new(dir),
                &clean_notes(&text),
                rest.first().map(Path::new),
            )
        }
        [cmd @ ("changelog" | "changelog-check"), version, notes, rest @ ..] if rest.len() <= 1 => {
            let text = fs::read_to_string(notes).with_context(|| format!("无法读取更新说明 {notes}"))?;
            let notes = clean_notes(&text);
            let path = rest.first().copied().unwrap_or(CHANGELOG_FILE);
            let current = fs::read_to_string(path).with_context(|| format!("无法读取 {path}"))?;
            if *cmd == "changelog" {
                fs::write(path, add_to_changelog(&current, version, &notes, &today())?)?;
                println!("已把 {version} 的更新说明写入 {path}");
                Ok(())
            } else {
                check_changelog(&current, version, &notes)?;
                println!("{path} 中 {version} 的条目与更新说明一致");
                Ok(())
            }
        }
        _ => bail!(
            "用法: release-tool keygen | release-tool manifest <版本号> <目录> [更新说明.md [字体目录]]\n\
             | release-tool changelog <版本号> <更新说明.md> [CHANGELOG.md]\n\
             | release-tool changelog-check <版本号> <更新说明.md> [CHANGELOG.md]"
        ),
    }
}

fn keygen() -> anyhow::Result<()> {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| anyhow::anyhow!("生成密钥失败"))?;
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|_| anyhow::anyhow!("密钥无效"))?;
    println!("private: {}", BASE64.encode(pkcs8.as_ref()));
    println!("public: {}", BASE64.encode(pair.public_key().as_ref()));
    Ok(())
}

/// 发布说明中只给开发者看的部分不进入程序内的更新说明：
/// `<!-- 更新说明结束 -->` 之后的内容、HTML 注释、Claude Code 的署名行。
fn clean_notes(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut text = text.split(NOTES_END).next().unwrap_or_default().to_owned();
    while let Some(start) = text.find("<!--") {
        let end = text[start..].find("-->").map_or(text.len(), |i| start + i + 3);
        text.replace_range(start..end, "");
    }
    text.lines()
        .filter(|line| !line.contains("Generated with [Claude Code]"))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

const NOTES_END: &str = "<!-- 更新说明结束 -->";

/// 更新说明在 CHANGELOG.md 中的正文：标题降一级，忽略空行差异。
fn changelog_body(notes: &str) -> anyhow::Result<String> {
    let body = changelog::normalize(&changelog::demote_headings(notes));
    ensure!(
        !body.is_empty(),
        "更新说明为空（PR 描述中「更新说明结束」之前没有内容）"
    );
    Ok(body)
}

fn parse_version(version: &str) -> anyhow::Result<semver::Version> {
    semver::Version::parse(version.trim().trim_start_matches('v')).with_context(|| format!("版本号格式错误: {version}"))
}

/// 各个 `## ` 版本标题所在的行号及其版本（代码块内的不算）。
fn version_headings(lines: &[&str]) -> Vec<(usize, Option<semver::Version>)> {
    let mut in_code = false;
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        }
        if !in_code && line.starts_with("## ") {
            out.push((i, changelog::parse(line).pop().map(|e| e.version)));
        }
    }
    out
}

/// 把这个版本的条目放到最上面（在第一个版本标题之前）；已有这个版本的条目时原地替换，保留原来的日期。
fn add_to_changelog(text: &str, version: &str, notes: &str, date: &str) -> anyhow::Result<String> {
    let version = parse_version(version)?;
    let body = changelog_body(notes)?;
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.lines().collect();
    let headings = version_headings(&lines);
    let existing = headings.iter().position(|(_, v)| v.as_ref() == Some(&version));
    let (start, end, date) = match existing {
        Some(ix) => {
            let start = headings[ix].0;
            let end = headings.get(ix + 1).map_or(lines.len(), |h| h.0);
            let old_date = changelog::parse(lines[start]).pop().and_then(|e| e.date);
            (start, end, old_date.unwrap_or_else(|| date.to_owned()))
        }
        None => {
            let at = headings.first().map_or(lines.len(), |h| h.0);
            (at, at, date.to_owned())
        }
    };
    let entry = format!("{}\n\n{body}\n", changelog::heading(&version, Some(&date)));
    let before = lines[..start].join("\n");
    let after = lines[end..].join("\n");
    let mut out = before.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&entry);
    if !after.trim().is_empty() {
        out.push('\n');
        out.push_str(after.trim_end());
        out.push('\n');
    }
    Ok(out)
}

/// CHANGELOG.md 最上面的条目是这个版本，并且正文与更新说明一致。
fn check_changelog(text: &str, version: &str, notes: &str) -> anyhow::Result<()> {
    let version = parse_version(version)?;
    let expected = changelog_body(notes)?;
    let hint = "请在发布分支上运行 dev/changelog-from-pr.sh <PR 编号> 重新生成并提交";
    let entries = changelog::parse(text);
    let Some(top) = entries.first() else {
        bail!("CHANGELOG.md 中没有任何版本条目。{hint}");
    };
    ensure!(
        top.version == version,
        "CHANGELOG.md 最上面是 {}，应为 {version}。{hint}",
        top.version
    );
    let actual = changelog::normalize(&top.notes);
    if actual != expected {
        bail!(
            "CHANGELOG.md 中 {version} 的内容与 PR 描述的更新说明不一致。{hint}\n\
             ---- 应为 ----\n{expected}\n---- 实际 ----\n{actual}"
        );
    }
    Ok(())
}

/// 今天的日期（UTC，`YYYY-MM-DD`）。
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    civil_date((secs / 86_400) as i64)
}

/// 1970-01-01 起的天数 → `YYYY-MM-DD`（Howard Hinnant 的 civil_from_days）。
fn civil_date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// jsDelivr 单个文件的大小上限。
const JSDELIVR_MAX_FILE: u64 = 20 * 1024 * 1024;

/// 文件的大小与 SHA-256（小写十六进制）。
fn describe(path: &Path) -> anyhow::Result<(u64, String)> {
    let bytes = fs::read(path).with_context(|| format!("无法读取 {}", path.display()))?;
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    Ok((
        bytes.len() as u64,
        digest.as_ref().iter().map(|b| format!("{b:02x}")).collect(),
    ))
}

/// 字体目录中的 `.otf` / `.ttf` → `fonts` 条目（`file` 为 updates 分支中的路径 `fonts/<文件名>`）。
fn fonts(dir: &Path) -> anyhow::Result<serde_json::Map<String, serde_json::Value>> {
    let mut fonts = serde_json::Map::new();
    let mut names: Vec<String> = fs::read_dir(dir)
        .with_context(|| format!("无法读取字体目录 {}", dir.display()))?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".otf") || n.ends_with(".ttf"))
        .collect();
    names.sort();
    for name in names {
        let (size, sha256) = describe(&dir.join(&name))?;
        ensure!(
            size < JSDELIVR_MAX_FILE,
            "{name} 有 {size} 字节，超过 jsDelivr 单文件 20MB 的上限"
        );
        let key = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
        println!("字体 {key}: {name} ({size} 字节)");
        fonts.insert(
            key.to_owned(),
            serde_json::json!({ "file": format!("fonts/{name}"), "size": size, "sha256": sha256 }),
        );
    }
    Ok(fonts)
}

fn manifest(version: &str, dir: &Path, notes: &str, font_dir: Option<&Path>) -> anyhow::Result<()> {
    let bare = version.trim_start_matches('v');
    semver::Version::parse(bare).with_context(|| format!("版本号格式错误: {version}"))?;
    let prefix = format!("sub-adjust_v{bare}_update_");

    let mut packages = serde_json::Map::new();
    let mut names: Vec<String> = fs::read_dir(dir)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    for name in names {
        let Some(key) = name.strip_prefix(&prefix).and_then(|k| k.strip_suffix(".tar.gz")) else {
            continue;
        };
        let (size, sha256) = describe(&dir.join(&name))?;
        println!("{key}: {name} ({size} 字节)");
        packages.insert(
            key.to_owned(),
            serde_json::json!({ "file": name, "size": size, "sha256": sha256 }),
        );
    }
    ensure!(!packages.is_empty(), "{} 中没有 {prefix}*.tar.gz", dir.display());

    let mut body = serde_json::json!({ "version": bare, "notes": notes, "packages": packages });
    if let Some(font_dir) = font_dir {
        body["fonts"] = fonts(font_dir)?.into();
    }
    let json = serde_json::to_vec_pretty(&body)?;
    let secret = std::env::var("UPDATE_SIGNING_KEY").context("未设置环境变量 UPDATE_SIGNING_KEY")?;
    let pkcs8 = BASE64
        .decode(secret.trim())
        .context("UPDATE_SIGNING_KEY 不是有效的 base64")?;
    let pair = Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|_| anyhow::anyhow!("UPDATE_SIGNING_KEY 不是有效的密钥"))?;
    ensure!(
        BASE64.encode(pair.public_key().as_ref()) == PUBLIC_KEY.trim(),
        "签名私钥与程序内置的公钥不匹配"
    );
    fs::write(dir.join("latest.json"), &json)?;
    fs::write(dir.join("latest.json.sig"), BASE64.encode(pair.sign(&json).as_ref()))?;
    println!("已生成并签名 latest.json（版本 {bare}）");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_keep_only_user_facing_text() {
        let pr = "## 新功能\r\n- 一键更新\r\n<!-- 内部备注 -->\r\n\r\n🤖 Generated with [Claude Code](https://claude.com/claude-code)\r\n";
        assert_eq!(clean_notes(pr), "## 新功能\n- 一键更新");
        let with_end = format!("用户看的\n{NOTES_END}\n## 截图\n![x](y.png)");
        assert_eq!(clean_notes(&with_end), "用户看的");
        assert_eq!(clean_notes("没有结束的注释 <!-- abc"), "没有结束的注释");
    }

    const LOG: &str =
        "# Changelog\n\n<!-- note -->\n\n## v1.1.0 - 2026-01-01\n\n- old\n\n## v1.0.0 - 2025-01-01\n\n- first\n";

    #[test]
    fn changelog_entry_goes_on_top_and_matches_check() {
        let pr = format!("## New\r\n\r\n- one\n\n\n- two  \n{NOTES_END}\n## Internal\n- x\n");
        let notes = clean_notes(&pr);
        let out = add_to_changelog(LOG, "v1.2.0", &notes, "2026-02-03").unwrap();
        assert_eq!(
            out,
            "# Changelog\n\n<!-- note -->\n\n## v1.2.0 - 2026-02-03\n\n### New\n\n- one\n\n- two\n\n\
             ## v1.1.0 - 2026-01-01\n\n- old\n\n## v1.0.0 - 2025-01-01\n\n- first\n"
        );
        check_changelog(&out, "1.2.0", &notes).unwrap();
        let entries = changelog::parse(&out);
        assert_eq!(changelog::position(&entries, "1.2.0"), Some(0));
        // 再运行一次：替换而不是重复添加，保留原来的日期
        let again = add_to_changelog(&out, "1.2.0", "- changed", "2026-09-09").unwrap();
        assert!(again.contains("## v1.2.0 - 2026-02-03\n\n- changed\n\n## v1.1.0"));
        assert_eq!(changelog::parse(&again).len(), 3);
    }

    #[test]
    fn changelog_check_rejects_mismatch() {
        assert!(check_changelog(LOG, "1.1.0", "- old").is_ok());
        let err = check_changelog(LOG, "1.2.0", "- old").unwrap_err().to_string();
        assert!(err.contains("1.1.0"), "{err}");
        let err = check_changelog(LOG, "1.1.0", "- new").unwrap_err().to_string();
        assert!(err.contains("- new"), "{err}");
        assert!(check_changelog(LOG, "1.1.0", "").is_err(), "更新说明不能为空");
        assert!(add_to_changelog(LOG, "not-a-version", "- a", "2026-01-01").is_err());
    }

    #[test]
    fn changelog_into_empty_file() {
        let out = add_to_changelog("", "2.0.0", "- a", "2026-01-01").unwrap();
        assert_eq!(out, "## v2.0.0 - 2026-01-01\n\n- a\n");
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(20_454), "2026-01-01");
        assert_eq!(civil_date(11_016), "2000-02-29");
    }

    #[test]
    fn fonts_are_listed_by_file_stem() {
        let dir = std::env::temp_dir().join(format!("release-tool-fonts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("NotoSansCJKsc-Regular.otf"), b"font").unwrap();
        fs::write(dir.join("README.md"), b"x").unwrap();
        let fonts = fonts(&dir).unwrap();
        assert_eq!(fonts.len(), 1);
        let entry = &fonts["NotoSansCJKsc-Regular"];
        assert_eq!(entry["file"], "fonts/NotoSansCJKsc-Regular.otf");
        assert_eq!(entry["size"], 4);
        fs::remove_dir_all(dir).unwrap();
    }
}
