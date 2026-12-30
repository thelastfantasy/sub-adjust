//! 自动更新：后台检查 → 下载 → 校验，然后等用户点击"立即更新"才替换 → 重启。
//!
//! - 下载好的更新包只放在缓存目录里；用户不确认，安装位置的文件不会有任何改动。
//! - 版本信息 `latest.json` 必须有正确的 Ed25519 签名，更新包按其中的 SHA-256 校验（[`manifest`]）。
//! - 依次尝试 jsDelivr、GitHub、公共加速代理，照顾国内网络（[`net`]）。
//! - 只更新便携版本，安装目录交给安装程序或包管理器（[`install`]）。
//! - 重启后新进程报告"已正常启动"，旧进程才退出；超时则恢复旧版本（[`relaunch`]）。
//!
//! 设置环境变量 `SUB_ADJUST_NO_UPDATE=1` 可关闭自动更新。

pub mod font;
pub mod install;
pub mod manifest;
mod net;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};

pub use install::Kind;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// 不能一键更新时引导用户去下载的页面。
pub const RELEASES_URL: &str = "https://github.com/thelastfantasy/sub-adjust/releases/latest";
/// 新进程启动成功后写入这个环境变量指定的文件，通知旧进程退出。
const HANDSHAKE_ENV: &str = "SUB_ADJUST_UPDATE_HANDSHAKE";
/// 重启时用来恢复界面状态的文件。
pub const RESTORE_ENV: &str = "SUB_ADJUST_RESTORE";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// 更新的配置。正式版固定使用官方源与内置公钥；
/// 调试构建默认不更新，可通过环境变量指向本地服务器测试完整流程。
#[derive(Debug, Clone)]
pub struct Config {
    sources: net::Sources,
    public_key: Vec<u8>,
    cache_dir: PathBuf,
    install: install::Env,
}

impl Config {
    /// 从环境读取配置；自动更新被关闭或不可用时返回原因。
    pub fn from_env() -> Result<Self, String> {
        if std::env::var_os("SUB_ADJUST_NO_UPDATE").is_some_and(|v| !v.is_empty() && v != "0") {
            return Err("已通过 SUB_ADJUST_NO_UPDATE 关闭自动更新".into());
        }
        let mut config = Config {
            sources: net::Sources::Official,
            public_key: manifest::decode_public_key(manifest::PUBLIC_KEY).map_err(|e| e.to_string())?,
            cache_dir: cache_dir().ok_or("无法确定缓存目录")?,
            install: install::Env::current(),
        };
        if cfg!(debug_assertions) {
            // 调试构建（cargo run）不能把自己替换成正式版；只有显式指定测试源时才走更新流程
            let var = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
            let source = var("SUB_ADJUST_UPDATE_SOURCE").ok_or("调试构建不自动更新")?;
            config.sources = net::Sources::Custom(source);
            if let Some(key) = var("SUB_ADJUST_UPDATE_PUBKEY") {
                config.public_key = manifest::decode_public_key(&key).map_err(|e| e.to_string())?;
            }
            if let Some(dir) = var("SUB_ADJUST_UPDATE_CACHE") {
                config.cache_dir = PathBuf::from(dir);
            }
        }
        Ok(config)
    }
}

fn cache_dir() -> Option<PathBuf> {
    let home = || std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".cache")))
    };
    Some(base?.join("sub-adjust"))
}

/// 追加一行到更新日志（GUI 版没有控制台，出问题时可以看这个文件）。
pub fn log(message: &str) {
    ::log::info!("{message}");
    let Some(dir) = cache_dir() else { return };
    let path = dir.join("update.log");
    let _ = std::fs::create_dir_all(&dir);
    if path.metadata().is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{secs}] v{CURRENT_VERSION}: {message}");
    }
}

pub enum Outcome {
    UpToDate,
    /// 上次更新到该版本失败，或新版本没有当前平台的更新包。
    Skipped(String),
    Available(Available),
    /// 有新版本，但当前安装方式不能一键更新（deb 等安装目录、目录不可写、程序改过名），需要用户自己更新。
    Manual(Manual),
}

/// 需要用户用包管理器或重新下载来安装的新版本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manual {
    pub version: String,
    pub notes: String,
    /// 不能一键更新的原因。
    pub reason: String,
}

/// 已下载并校验、等待用户确认的更新。此时只有缓存目录中多了更新包。
#[derive(Debug, Clone)]
pub struct Available {
    pub version: String,
    /// 更新内容（Markdown），来自签名的版本信息。
    pub notes: String,
    kind: Kind,
    payload: PathBuf,
    package: manifest::Package,
    cache_dir: PathBuf,
}

impl Available {
    /// 用户确认更新后调用：重新校验更新包，解压到安装位置旁边，准备替换。
    pub fn stage(&self) -> anyhow::Result<Ready> {
        net::verify_file(&self.payload, &self.package).context("更新包校验失败")?;
        Ok(Ready {
            version: self.version.clone(),
            kind: self.kind.clone(),
            staged: install::stage(&self.payload, &self.kind)?,
            cache_dir: self.cache_dir.clone(),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(version: &str) -> Self {
        Self {
            version: version.into(),
            notes: String::new(),
            kind: Kind::LinuxPortable {
                dir: PathBuf::new(),
                arch: "x86_64",
            },
            payload: PathBuf::new(),
            package: manifest::Package {
                file: String::new(),
                size: 0,
                sha256: String::new(),
            },
            cache_dir: PathBuf::new(),
        }
    }
}

/// 已解压、等待替换的更新。
pub struct Ready {
    pub version: String,
    kind: Kind,
    staged: install::Staged,
    cache_dir: PathBuf,
}

/// 检查并下载更新（阻塞，需在后台线程中调用）。不会改动安装位置的文件。
pub fn prepare(config: &Config) -> anyhow::Result<Outcome> {
    let detected = install::detect(&config.install, install::is_writable);
    if let Ok(kind) = &detected {
        kind.cleanup();
    }
    let manifest = net::fetch_manifest(&config.sources, &config.public_key)?;
    if !manifest::is_newer(&manifest.version, CURRENT_VERSION) {
        return Ok(Outcome::UpToDate);
    }
    // 不能一键更新时仍然告诉用户有新版本，由用户自己更新
    let kind = match detected {
        Ok(kind) => kind,
        Err(reason) => {
            return Ok(Outcome::Manual(Manual {
                version: manifest.version,
                notes: manifest.notes,
                reason,
            }));
        }
    };
    if failed_version(&config.cache_dir).as_deref() == Some(manifest.version.as_str()) {
        return Ok(Outcome::Skipped(format!(
            "上次更新到 {} 失败，等待下一个版本",
            manifest.version
        )));
    }
    let key = kind.package_key();
    let Some(pkg) = manifest.packages.get(&key) else {
        return Ok(Outcome::Skipped(format!("{} 没有 {key} 的更新包", manifest.version)));
    };
    let payload = net::download(
        &config.sources,
        &manifest.version,
        pkg,
        &config.cache_dir.join("update"),
    )?;
    log(&format!("已下载 {}，等待用户确认", manifest.version));
    Ok(Outcome::Available(Available {
        version: manifest.version,
        notes: manifest.notes,
        kind,
        payload,
        package: pkg.clone(),
        cache_dir: config.cache_dir.clone(),
    }))
}

impl Ready {
    /// 只替换文件，不重启（命令行 `update` 使用）。
    pub fn install(self) -> anyhow::Result<String> {
        self.staged.apply()?.commit();
        clean_downloads(&self.cache_dir);
        log(&format!("已更新到 {}", self.version));
        Ok(self.version)
    }

    /// 替换文件并启动新版本，新版本报告启动成功后返回 `Ok`，调用方随即退出。
    /// 新版本没能正常启动时恢复旧文件、记下这个版本不再重试，并返回错误（旧进程继续运行）。
    pub fn install_and_relaunch(self, restore: Option<&Path>) -> anyhow::Result<String> {
        let applied = self.staged.apply()?;
        match relaunch(&self.kind.launch_path(), restore) {
            Ok(()) => {
                applied.commit();
                clean_downloads(&self.cache_dir);
                log(&format!("已更新到 {} 并重启", self.version));
                Ok(self.version)
            }
            Err(e) => {
                let restored = applied.rollback();
                record_failed_version(&self.cache_dir, &self.version);
                log(&format!("新版本 {} 启动失败，已恢复旧版本：{e:#}", self.version));
                restored?;
                Err(e)
            }
        }
    }
}

fn clean_downloads(cache_dir: &Path) {
    let _ = std::fs::remove_dir_all(cache_dir.join("update"));
}

fn failed_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("update-failed-version")
}

fn failed_version(cache_dir: &Path) -> Option<String> {
    Some(std::fs::read_to_string(failed_file(cache_dir)).ok()?.trim().to_owned())
}

fn record_failed_version(cache_dir: &Path, version: &str) {
    let _ = std::fs::create_dir_all(cache_dir);
    let _ = std::fs::write(failed_file(cache_dir), version);
}

/// 启动 `program`，等待它通过握手文件报告启动成功。
fn relaunch(program: &Path, restore: Option<&Path>) -> anyhow::Result<()> {
    let handshake = std::env::temp_dir().join(format!("sub-adjust-handshake-{}", std::process::id()));
    let _ = std::fs::remove_file(&handshake);
    let mut cmd = Command::new(program);
    cmd.env(HANDSHAKE_ENV, &handshake).env_remove(RESTORE_ENV);
    if let Some(restore) = restore {
        cmd.env(RESTORE_ENV, restore);
    }
    if let Ok(cwd) = std::env::current_dir() {
        cmd.current_dir(cwd);
    }
    let mut child = cmd.spawn().with_context(|| format!("无法启动 {}", program.display()))?;
    let start = Instant::now();
    loop {
        if handshake.exists() {
            let _ = std::fs::remove_file(&handshake);
            return Ok(());
        }
        if let Some(status) = child.try_wait()? {
            bail!("新版本启动后立即退出（{status}）");
        }
        if start.elapsed() > HANDSHAKE_TIMEOUT {
            let _ = child.kill();
            bail!("新版本 {} 秒内没有完成启动", HANDSHAKE_TIMEOUT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// 由自动更新启动的新进程在窗口正常打开后调用，通知旧进程退出。
pub fn report_started() {
    if let Some(path) = std::env::var_os(HANDSHAKE_ENV) {
        let _ = std::fs::write(path, b"ok");
        // SAFETY: 在主线程启动阶段调用，此时没有其他线程读取环境变量
        unsafe { std::env::remove_var(HANDSHAKE_ENV) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(windows)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(format!("{name}.cmd"));
        std::fs::write(&path, format!("@echo off\r\n{body}\r\n")).unwrap();
        path
    }

    #[test]
    fn relaunch_waits_for_handshake() {
        let dir = std::env::temp_dir().join(format!("sub-adjust-relaunch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (ok, exits) = if cfg!(windows) {
            (
                format!("echo ok> \"%{HANDSHAKE_ENV}%\"\r\nping -n 3 127.0.0.1 >nul"),
                "exit /b 3".to_owned(),
            )
        } else {
            (format!("echo ok > \"${HANDSHAKE_ENV}\"\nsleep 2"), "exit 3".to_owned())
        };
        relaunch(&script(&dir, "good", &ok), None).unwrap();
        let err = relaunch(&script(&dir, "crash", &exits), None).unwrap_err();
        assert!(err.to_string().contains("立即退出"), "{err}");
        assert!(relaunch(&dir.join("missing"), None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn tar_gz(name: &str, data: &[u8]) -> Vec<u8> {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, name, data).unwrap();
        builder.into_inner().unwrap().finish().unwrap()
    }

    /// 检查和下载不改动安装位置；只有调用 `stage` 并安装（即用户点击"立即更新"）后才替换。
    #[test]
    fn nothing_is_replaced_until_confirmed() {
        let root = std::env::temp_dir().join(format!("sub-adjust-confirm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("portable");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("sub-adjust");
        std::fs::write(&exe, b"old").unwrap();

        let key = manifest::tests::keypair();
        let payload = tar_gz("sub-adjust", b"new");
        let file = "sub-adjust_v9.9.9_update_linux-x86_64.tar.gz";
        let json = serde_json::to_vec(&serde_json::json!({
            "version": "9.9.9",
            "notes": "## 更新内容\n- 中文说明",
            "packages": { "linux-x86_64": {
                "file": file,
                "size": payload.len(),
                "sha256": manifest::sha256_hex(&payload[..]).unwrap(),
            } },
        }))
        .unwrap();
        let (addr, _) = net::tests::serve(vec![
            (
                format!("/{}", manifest::SIGNATURE_FILE),
                manifest::tests::sign(&key, &json),
            ),
            (format!("/{}", manifest::MANIFEST_FILE), json),
            (format!("/{file}"), payload),
        ]);
        let config = Config {
            sources: net::Sources::Custom(addr),
            public_key: ring::signature::KeyPair::public_key(&key).as_ref().to_vec(),
            cache_dir: root.join("cache"),
            install: install::Env {
                os: "linux",
                arch: "x86_64",
                exe: Some(exe.clone()),
                appimage: None,
            },
        };

        let Outcome::Available(available) = prepare(&config).unwrap() else {
            panic!("应发现新版本");
        };
        assert_eq!(available.version, "9.9.9");
        assert_eq!(available.notes, "## 更新内容\n- 中文说明");
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        entries.sort();
        assert_eq!(entries, ["sub-adjust"], "未确认时安装目录不应出现任何新文件");
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");

        // 再次检查同样不改动（下载过的更新包直接复用）
        assert!(matches!(prepare(&config).unwrap(), Outcome::Available(_)));
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");

        // 缓存中的更新包被改动时拒绝安装
        std::fs::write(&available.payload, b"tampered").unwrap();
        assert!(available.stage().is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");

        let Outcome::Available(available) = prepare(&config).unwrap() else {
            panic!("应发现新版本");
        };
        assert_eq!(available.stage().unwrap().install().unwrap(), "9.9.9");
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn installed_copies_are_told_about_new_versions_without_downloading() {
        let root = std::env::temp_dir().join(format!("sub-adjust-manual-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let key = manifest::tests::keypair();
        let json = serde_json::to_vec(&serde_json::json!({
            "version": "9.9.9",
            "notes": "说明",
            "packages": { "linux-x86_64": { "file": "x.tar.gz", "size": 1, "sha256": "00" } },
        }))
        .unwrap();
        let (addr, hits) = net::tests::serve(vec![
            (
                format!("/{}", manifest::SIGNATURE_FILE),
                manifest::tests::sign(&key, &json),
            ),
            (format!("/{}", manifest::MANIFEST_FILE), json),
        ]);
        let config = Config {
            sources: net::Sources::Custom(addr),
            public_key: ring::signature::KeyPair::public_key(&key).as_ref().to_vec(),
            cache_dir: root.join("cache"),
            install: install::Env {
                os: "linux",
                arch: "x86_64",
                exe: Some(PathBuf::from("/usr/bin/sub-adjust")),
                appimage: None,
            },
        };
        let Outcome::Manual(manual) = prepare(&config).unwrap() else {
            panic!("deb 安装的程序应提示有新版本");
        };
        assert_eq!(manual.version, "9.9.9");
        assert_eq!(manual.notes, "说明");
        assert!(manual.reason.contains("/usr/bin"), "{}", manual.reason);
        // 只取了版本信息与签名，没有下载更新包
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(!root.join("cache/update").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_version_is_remembered() {
        let dir = std::env::temp_dir().join(format!("sub-adjust-failed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(failed_version(&dir), None);
        record_failed_version(&dir, "9.9.9");
        assert_eq!(failed_version(&dir).as_deref(), Some("9.9.9"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
