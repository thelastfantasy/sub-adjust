//! 按需下载中文字体：系统缺少中文字体时，把完整的 Noto Sans CJK SC 装到用户字体目录。
//!
//! 字体文件由发布流程放在 updates 分支，并写进签名的 `latest.json`（`fonts`），
//! 下载复用一键更新的多源下载与 SHA-256 校验，所以从镜像下载也不会被篡改。
//! 不受 `SUB_ADJUST_NO_UPDATE` 影响：这是用户点击后才进行的下载。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context as _;

use super::{Config, cache_dir, manifest, net};

/// `latest.json` 中 `fonts` 的键。
pub const CJK_FONT: &str = "NotoSansCJKsc-Regular";

/// 用户字体目录下的子目录：`$XDG_DATA_HOME/fonts/sub-adjust`（默认 `~/.local/share/fonts/sub-adjust`），
/// 不需要 root 权限，fontconfig 与本程序都会读取。
pub fn font_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::gui::workdir::home_dir().map(|h| h.join(".local/share")))?;
    Some(base.join("fonts").join("sub-adjust"))
}

/// 下载并安装中文字体，返回安装后的路径。阻塞，需在后台线程中调用。
pub fn download_cjk_font() -> anyhow::Result<PathBuf> {
    let config = config()?;
    let dir = font_dir().context("无法确定字体目录")?;
    install_font(&config, CJK_FONT, &dir)
}

/// 与 [`Config::from_env`] 相同的下载源与公钥，但不受 `SUB_ADJUST_NO_UPDATE` 影响。
fn config() -> anyhow::Result<Config> {
    let mut config = Config {
        sources: net::Sources::Official,
        public_key: manifest::decode_public_key(manifest::PUBLIC_KEY)?,
        cache_dir: cache_dir().context("无法确定缓存目录")?,
        install: super::install::Env::current(),
    };
    if cfg!(debug_assertions) {
        let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        if let Some(source) = var("SUB_ADJUST_UPDATE_SOURCE") {
            config.sources = net::Sources::Custom(source);
        }
        if let Some(key) = var("SUB_ADJUST_UPDATE_PUBKEY") {
            config.public_key = manifest::decode_public_key(&key)?;
        }
    }
    Ok(config)
}

fn install_font(config: &Config, key: &str, dir: &Path) -> anyhow::Result<PathBuf> {
    let manifest = net::fetch_manifest(&config.sources, &config.public_key)?;
    let pkg = manifest
        .fonts
        .get(key)
        .with_context(|| format!("版本信息中没有字体 {key}"))?;
    let downloaded = net::download_branch_file(&config.sources, pkg, &config.cache_dir.join("fonts"))?;
    let name = downloaded.file_name().context("字体文件名无效")?;
    fs::create_dir_all(dir).with_context(|| format!("无法创建 {}", dir.display()))?;
    let dest = dir.join(name);
    // 先复制到同一目录下的临时文件再改名，fontconfig 不会读到不完整的文件
    let tmp = dir.join(format!(".{}.part", name.to_string_lossy()));
    fs::copy(&downloaded, &tmp).with_context(|| format!("无法写入 {}", dir.display()))?;
    fs::rename(&tmp, &dest)?;
    let _ = fs::remove_file(&downloaded);
    super::log(&format!("已安装字体 {}", dest.display()));
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_signed_font_from_updates_branch() {
        let root = std::env::temp_dir().join(format!("sub-adjust-font-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let font = b"fake font data".to_vec();
        let file = "fonts/NotoSansCJKsc-Regular.otf";
        let key = manifest::tests::keypair();
        let json = serde_json::to_vec(&serde_json::json!({
            "version": "9.9.9",
            "packages": {},
            "fonts": { CJK_FONT: {
                "file": file,
                "size": font.len(),
                "sha256": manifest::sha256_hex(&font[..]).unwrap(),
            } },
        }))
        .unwrap();
        let (addr, _) = net::tests::serve(vec![
            (
                format!("/{}", manifest::SIGNATURE_FILE),
                manifest::tests::sign(&key, &json),
            ),
            (format!("/{}", manifest::MANIFEST_FILE), json),
            (format!("/{file}"), font.clone()),
        ]);
        let config = Config {
            sources: net::Sources::Custom(addr),
            public_key: ring::signature::KeyPair::public_key(&key).as_ref().to_vec(),
            cache_dir: root.join("cache"),
            install: super::super::install::Env::default(),
        };
        let fonts = root.join("fonts");
        let path = install_font(&config, CJK_FONT, &fonts).unwrap();
        assert_eq!(path, fonts.join("NotoSansCJKsc-Regular.otf"));
        assert_eq!(fs::read(&path).unwrap(), font);
        // 清单里没有这个字体时报错，不写任何文件
        assert!(install_font(&config, "Missing", &root.join("other")).is_err());
        assert!(!root.join("other").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_tampered_font() {
        let root = std::env::temp_dir().join(format!("sub-adjust-font-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let file = "fonts/x.otf";
        let key = manifest::tests::keypair();
        let json = serde_json::to_vec(&serde_json::json!({
            "version": "9.9.9",
            "packages": {},
            "fonts": { "x": { "file": file, "size": 4, "sha256": manifest::sha256_hex(&b"good"[..]).unwrap() } },
        }))
        .unwrap();
        let (addr, _) = net::tests::serve(vec![
            (
                format!("/{}", manifest::SIGNATURE_FILE),
                manifest::tests::sign(&key, &json),
            ),
            (format!("/{}", manifest::MANIFEST_FILE), json),
            (format!("/{file}"), b"evil".to_vec()),
        ]);
        let config = Config {
            sources: net::Sources::Custom(addr),
            public_key: ring::signature::KeyPair::public_key(&key).as_ref().to_vec(),
            cache_dir: root.join("cache"),
            install: super::super::install::Env::default(),
        };
        assert!(install_font(&config, "x", &root.join("fonts")).is_err());
        assert!(!root.join("fonts/x.otf").exists());
        let _ = fs::remove_dir_all(root);
    }
}
