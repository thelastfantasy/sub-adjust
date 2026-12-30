//! 发布辅助工具（只在 CI 中使用，不随程序发布）。
//!
//! - `release-tool keygen`：生成 Ed25519 密钥对，输出私钥（PKCS#8，base64）与公钥（base64）。
//! - `release-tool manifest <版本号> <目录> [更新说明.md]`：根据目录中的 `sub-adjust_<版本号>_update_<平台>.tar.gz`
//!   生成 `latest.json`，并用环境变量 `UPDATE_SIGNING_KEY` 中的私钥签名得到 `latest.json.sig`。
//!   更新说明（发布说明）一并写入并签名，程序在"有新版本"和"已更新"的提示中显示。
//!   私钥对应的公钥必须与程序内置的公钥一致，否则拒绝签名（避免发布用户无法验证的更新）。

use std::fs;
use std::path::Path;

use anyhow::{Context as _, bail, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair as _};

const PUBLIC_KEY: &str = include_str!("../../sub-adjust/src/update/public_key.txt");

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["keygen"] => keygen(),
        ["manifest", version, dir] => manifest(version, Path::new(dir), ""),
        ["manifest", version, dir, notes] => {
            let text = fs::read_to_string(notes).with_context(|| format!("无法读取更新说明 {notes}"))?;
            manifest(version, Path::new(dir), &clean_notes(&text))
        }
        _ => bail!("用法: release-tool keygen | release-tool manifest <版本号> <目录> [更新说明.md]"),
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

fn manifest(version: &str, dir: &Path, notes: &str) -> anyhow::Result<()> {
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
        let bytes = fs::read(dir.join(&name))?;
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let sha256: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        println!("{key}: {name} ({} 字节)", bytes.len());
        packages.insert(
            key.to_owned(),
            serde_json::json!({ "file": name, "size": bytes.len(), "sha256": sha256 }),
        );
    }
    ensure!(!packages.is_empty(), "{} 中没有 {prefix}*.tar.gz", dir.display());

    let json =
        serde_json::to_vec_pretty(&serde_json::json!({ "version": bare, "notes": notes, "packages": packages }))?;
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
}
