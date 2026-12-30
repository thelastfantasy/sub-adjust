//! 版本信息文件 `latest.json` 及其签名。
//!
//! 发布时 CI 生成 `latest.json`（版本号与各平台更新包的文件名、大小、SHA-256），
//! 并用 Ed25519 私钥签名得到 `latest.json.sig`（base64）。程序只信任签名正确的版本信息，
//! 更新包则通过其中记录的 SHA-256 校验，因此从任何镜像下载都无法被篡改。

use std::collections::BTreeMap;
use std::io::Read;

use anyhow::{Context as _, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

pub const MANIFEST_FILE: &str = "latest.json";
pub const SIGNATURE_FILE: &str = "latest.json.sig";

/// 正式发布使用的公钥（base64），私钥只保存在 GitHub Secrets 中。
pub const PUBLIC_KEY: &str = include_str!("public_key.txt");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// 不带 `v` 前缀的版本号，例如 `2.4.0`。
    pub version: String,
    /// 更新内容（Markdown），来自发布说明。
    #[serde(default)]
    pub notes: String,
    /// 平台标识（见 [`crate::update::install::Kind::package_key`]）→ 更新包。
    pub packages: BTreeMap<String, Package>,
    /// 字体名 → 字体文件（`file` 为 updates 分支中的路径，如 `fonts/NotoSansCJKsc-Regular.otf`），
    /// 系统缺少中文字体时按需下载，见 [`crate::update::font`]。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fonts: BTreeMap<String, Package>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub file: String,
    pub size: u64,
    /// 小写十六进制。
    pub sha256: String,
}

/// 解码 base64 公钥，长度必须为 32 字节。
pub fn decode_public_key(text: &str) -> anyhow::Result<Vec<u8>> {
    let key = BASE64.decode(text.trim()).context("公钥不是有效的 base64")?;
    if key.len() != 32 {
        bail!("公钥长度应为 32 字节，实际为 {}", key.len());
    }
    Ok(key)
}

/// 校验签名并解析版本信息。签名不对时返回错误，不会解析内容。
pub fn verify(json: &[u8], signature: &[u8], public_key: &[u8]) -> anyhow::Result<Manifest> {
    let text = std::str::from_utf8(signature).context("签名文件不是文本")?;
    let signature = BASE64.decode(text.trim()).context("签名不是有效的 base64")?;
    UnparsedPublicKey::new(&ED25519, public_key)
        .verify(json, &signature)
        .map_err(|_| anyhow::anyhow!("版本信息签名校验失败"))?;
    let manifest: Manifest = serde_json::from_slice(json).context("版本信息格式错误")?;
    semver::Version::parse(&manifest.version).context("版本号格式错误")?;
    Ok(manifest)
}

/// `candidate` 是否比 `current` 新。无法解析的版本号视为不新。
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (semver::Version::parse(candidate), semver::Version::parse(current)) {
        (Ok(c), Ok(cur)) => c > cur,
        _ => false,
    }
}

/// 计算 SHA-256，返回小写十六进制。
pub fn sha256_hex(mut reader: impl Read) -> std::io::Result<String> {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(ctx.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair as _};

    pub(crate) fn keypair() -> Ed25519KeyPair {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()
    }

    pub(crate) fn sign(key: &Ed25519KeyPair, json: &[u8]) -> Vec<u8> {
        BASE64.encode(key.sign(json).as_ref()).into_bytes()
    }

    fn sample() -> Vec<u8> {
        let mut packages = BTreeMap::new();
        packages.insert(
            "windows-x64".to_owned(),
            Package {
                file: "sub-adjust_v9.9.9_update_windows-x64.tar.gz".into(),
                size: 3,
                sha256: sha256_hex(&b"abc"[..]).unwrap(),
            },
        );
        serde_json::to_vec(&Manifest {
            version: "9.9.9".into(),
            notes: "## 新功能\n- 一键更新".into(),
            packages,
            fonts: BTreeMap::new(),
        })
        .unwrap()
    }

    #[test]
    fn embedded_public_key_is_valid() {
        decode_public_key(PUBLIC_KEY).unwrap();
    }

    #[test]
    fn accepts_valid_signature() {
        let key = keypair();
        let json = sample();
        let m = verify(&json, &sign(&key, &json), key.public_key().as_ref()).unwrap();
        assert_eq!(m.version, "9.9.9");
        assert_eq!(m.notes, "## 新功能\n- 一键更新");
        assert_eq!(
            m.packages["windows-x64"].sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rejects_tampered_content_wrong_key_and_garbage() {
        let key = keypair();
        let json = sample();
        let sig = sign(&key, &json);
        let mut tampered = json.clone();
        let pos = tampered.iter().position(|&b| b == b'9').unwrap();
        tampered[pos] = b'8';
        assert!(verify(&tampered, &sig, key.public_key().as_ref()).is_err(), "内容被改");
        assert!(
            verify(&json, &sig, keypair().public_key().as_ref()).is_err(),
            "换了密钥"
        );
        assert!(verify(&json, b"not base64!", key.public_key().as_ref()).is_err());
        assert!(verify(&json, b"", key.public_key().as_ref()).is_err());
    }

    #[test]
    fn rejects_signed_but_malformed_manifest() {
        let key = keypair();
        for json in [&br#"{"version":"abc","packages":{}}"#[..], b"[]"] {
            assert!(verify(json, &sign(&key, json), key.public_key().as_ref()).is_err());
        }
    }

    #[test]
    fn notes_are_optional() {
        let key = keypair();
        let json = br#"{"version":"9.9.9","packages":{}}"#;
        let m = verify(json, &sign(&key, json), key.public_key().as_ref()).unwrap();
        assert_eq!(m.notes, "");
    }

    #[test]
    fn version_ordering() {
        assert!(is_newer("2.4.0", "2.3.1"));
        assert!(is_newer("2.10.0", "2.9.9"));
        assert!(!is_newer("2.3.1", "2.3.1"));
        assert!(!is_newer("2.3.0", "2.3.1"), "不降级");
        assert!(!is_newer("garbage", "2.3.1"));
    }
}
