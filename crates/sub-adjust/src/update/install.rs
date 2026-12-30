//! 安装方式的识别与文件替换。
//!
//! 只更新用户自己放置的便携版本：Windows 解压目录、macOS 的 `.app`、Linux 的 AppImage 与解压版。
//! 安装目录（Program Files、scoop、/usr 等）由安装程序或包管理器负责，这里跳过。
//!
//! 替换步骤：更新包先解压到安装位置旁边的临时目录（与目标在同一磁盘，改名是原子的），
//! 然后把每个目标改名为 `.<名称>.old` 备份、再把新文件改名到位。任何一步失败都会恢复原样。
//! Windows 上正在运行的 exe 不能覆盖但可以改名，所以同样适用。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};

const STAGING_DIR: &str = ".sub-adjust-update";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Windows 解压版：目录中的 `sub-adjust.exe` 与 `sub-adjust-cli.exe`。
    Windows { dir: PathBuf },
    /// macOS 应用包。
    MacApp { bundle: PathBuf, arch: &'static str },
    /// Linux AppImage 文件。
    AppImage { file: PathBuf, arch: &'static str },
    /// Linux 解压版：目录中的 `sub-adjust`。
    LinuxPortable { dir: PathBuf, arch: &'static str },
}

/// 识别所需的环境信息，便于测试。
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub os: &'static str,
    pub arch: &'static str,
    pub exe: Option<PathBuf>,
    pub appimage: Option<PathBuf>,
}

impl Env {
    pub fn current() -> Self {
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            exe: std::env::current_exe().ok(),
            appimage: std::env::var_os("APPIMAGE").map(PathBuf::from),
        }
    }
}

/// 识别当前的安装方式；不支持自动更新时返回原因。
pub fn detect(env: &Env, writable: impl Fn(&Path) -> bool) -> Result<Kind, String> {
    let exe = env.exe.as_deref().ok_or("无法获取程序路径")?;
    let kind = match env.os {
        "windows" => {
            if env.arch != "x86_64" {
                return Err(format!("不支持的架构 {}", env.arch));
            }
            expect_file_name(exe, &["sub-adjust.exe", "sub-adjust-cli.exe"])?;
            Kind::Windows {
                dir: parent_of(exe).ok_or("程序路径无效")?,
            }
        }
        "macos" => {
            let bundle = exe
                .ancestors()
                .find(|p| p.extension().is_some_and(|e| e == "app"))
                .ok_or("不在 .app 中运行")?;
            let s = bundle.to_string_lossy();
            if s.contains("/AppTranslocation/") {
                return Err("macOS 以只读方式运行（App Translocation），请先把程序移到「应用程序」".into());
            }
            if s.starts_with("/Volumes/") {
                return Err("正在从磁盘映像中运行".into());
            }
            let arch = match env.arch {
                "aarch64" => "aarch64",
                "x86_64" => "x86_64",
                other => return Err(format!("不支持的架构 {other}")),
            };
            Kind::MacApp {
                bundle: bundle.to_path_buf(),
                arch,
            }
        }
        "linux" => {
            let arch = match env.arch {
                "x86_64" => "x86_64",
                "aarch64" => "aarch64",
                other => return Err(format!("不支持的架构 {other}")),
            };
            match &env.appimage {
                Some(file) => Kind::AppImage {
                    file: file.clone(),
                    arch,
                },
                None => {
                    expect_file_name(exe, &["sub-adjust"])?;
                    Kind::LinuxPortable {
                        dir: parent_of(exe).ok_or("程序路径无效")?,
                        arch,
                    }
                }
            }
        }
        other => return Err(format!("不支持的系统 {other}")),
    };
    let parent = kind.parent();
    // AppImage 是用户自己放置的单个文件，放在哪里都只看目录是否可写（.app 已在上面检查过）
    let check_location = !matches!(kind, Kind::MacApp { .. } | Kind::AppImage { .. });
    if check_location && crate::gui::workdir::is_installed_location_on(&parent, env.os) {
        return Err(format!("{} 是安装目录，请用安装程序或包管理器更新", parent.display()));
    }
    if !writable(&parent) {
        return Err(format!("没有 {} 的写入权限", parent.display()));
    }
    Ok(kind)
}

/// 便携版按固定文件名替换（更新包里就是这些名字），程序被改了名时不更新：
/// 否则会在旁边新建一个 `sub-adjust` 并启动它，改了名的程序一直是旧版。
fn expect_file_name(exe: &Path, names: &[&str]) -> Result<(), String> {
    let s = exe.to_string_lossy();
    let name = s.rsplit(['/', '\\']).next().unwrap_or_default();
    if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        Ok(())
    } else {
        Err(format!(
            "程序文件已改名为 {name}，无法自动更新；请把它改回 {} 或重新下载",
            names[0]
        ))
    }
}

/// 上一级目录。同时识别 `/` 与 `\\`，便于在任意平台上测试 Windows 路径。
fn parent_of(path: &Path) -> Option<PathBuf> {
    let s = path.to_string_lossy();
    let i = s.rfind(['/', '\\'])?;
    Some(PathBuf::from(&s[..i]))
}

/// 目录是否可写（实际创建一个临时文件来判断）。
pub fn is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".sub-adjust-write-test-{}", std::process::id()));
    let ok = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(&probe);
    ok
}

impl Kind {
    /// `latest.json` 中对应的平台标识。
    pub fn package_key(&self) -> String {
        match self {
            Kind::Windows { .. } => "windows-x64".into(),
            // 更新包按架构分开，已安装的 universal 版本会被替换为本机架构的版本
            Kind::MacApp { arch, .. } => format!("macos-{arch}"),
            Kind::AppImage { arch, .. } => format!("linux-{arch}-appimage"),
            Kind::LinuxPortable { arch, .. } => format!("linux-{arch}"),
        }
    }

    /// 被替换的文件所在的目录（临时目录与备份都放在这里）。
    fn parent(&self) -> PathBuf {
        let path = match self {
            Kind::Windows { dir } | Kind::LinuxPortable { dir, .. } => return dir.clone(),
            Kind::MacApp { bundle, .. } => bundle,
            Kind::AppImage { file, .. } => file,
        };
        path.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// （更新包内的相对路径，替换的目标）。
    fn targets(&self) -> Vec<(PathBuf, PathBuf)> {
        match self {
            Kind::Windows { dir } => ["sub-adjust.exe", "sub-adjust-cli.exe"]
                .iter()
                .map(|n| (PathBuf::from(n), dir.join(n)))
                .collect(),
            Kind::MacApp { bundle, .. } => vec![(PathBuf::from("sub-adjust.app"), bundle.clone())],
            Kind::AppImage { file, .. } => vec![(PathBuf::from("sub-adjust.AppImage"), file.clone())],
            Kind::LinuxPortable { dir, .. } => vec![(PathBuf::from("sub-adjust"), dir.join("sub-adjust"))],
        }
    }

    /// 更新后启动的程序。
    pub fn launch_path(&self) -> PathBuf {
        match self {
            Kind::Windows { dir } => dir.join("sub-adjust.exe"),
            Kind::MacApp { bundle, .. } => bundle.join("Contents/MacOS/sub-adjust"),
            Kind::AppImage { file, .. } => file.clone(),
            Kind::LinuxPortable { dir, .. } => dir.join("sub-adjust"),
        }
    }

    /// 删除上次更新留下的备份与临时目录。Windows 上旧进程可能尚未退出，删不掉时下次再删。
    pub fn cleanup(&self) {
        let _ = fs::remove_dir_all(self.parent().join(STAGING_DIR));
        for (_, target) in self.targets() {
            remove_any(&backup_path(&target));
        }
    }
}

fn backup_path(target: &Path) -> PathBuf {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    target.with_file_name(format!(".{name}.old"))
}

fn remove_any(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

/// 已解压、待替换的更新。
#[derive(Debug)]
pub struct Staged {
    kind: Kind,
    dir: PathBuf,
}

/// 把更新包解压到安装位置旁边，并检查其中包含所需的文件。
pub fn stage(payload: &Path, kind: &Kind) -> anyhow::Result<Staged> {
    let dir = kind.parent().join(STAGING_DIR);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).with_context(|| format!("无法创建 {}", dir.display()))?;
    let file = fs::File::open(payload)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    archive.set_preserve_permissions(true);
    archive.unpack(&dir).context("解压更新包失败")?;
    for (rel, _) in kind.targets() {
        if !dir.join(&rel).exists() {
            bail!("更新包中缺少 {}", rel.display());
        }
    }
    #[cfg(unix)]
    if let Kind::AppImage { .. } | Kind::LinuxPortable { .. } = kind {
        use std::os::unix::fs::PermissionsExt as _;
        for (rel, _) in kind.targets() {
            fs::set_permissions(dir.join(rel), fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(Staged {
        kind: kind.clone(),
        dir,
    })
}

/// 已替换、可回滚的更新。
#[derive(Debug)]
pub struct Applied {
    kind: Kind,
    /// （目标，备份）；备份为 `None` 表示目标原本不存在。
    moves: Vec<(PathBuf, Option<PathBuf>)>,
}

impl Staged {
    /// 用新文件替换旧文件。中途失败时恢复已替换的部分。
    pub fn apply(self) -> anyhow::Result<Applied> {
        let mut applied = Applied {
            kind: self.kind.clone(),
            moves: Vec::new(),
        };
        for (rel, target) in self.kind.targets() {
            if let Err(e) = replace(&self.dir.join(&rel), &target, &mut applied.moves) {
                let _ = applied.rollback_inner();
                return Err(e.context(format!("替换 {} 失败", target.display())));
            }
        }
        let _ = fs::remove_dir_all(&self.dir);
        Ok(applied)
    }
}

fn replace(new: &Path, target: &Path, moves: &mut Vec<(PathBuf, Option<PathBuf>)>) -> anyhow::Result<()> {
    let backup = target.exists().then(|| backup_path(target));
    if let Some(backup) = &backup {
        remove_any(backup);
        fs::rename(target, backup)?;
    }
    moves.push((target.to_path_buf(), backup));
    fs::rename(new, target)?;
    Ok(())
}

impl Applied {
    /// 更新已确认成功：删除备份（删不掉的留给下次启动清理）。
    pub fn commit(self) {
        self.kind.cleanup();
    }

    /// 恢复旧文件。
    pub fn rollback(mut self) -> anyhow::Result<()> {
        self.rollback_inner()
    }

    fn rollback_inner(&mut self) -> anyhow::Result<()> {
        let mut result = Ok(());
        for (target, backup) in self.moves.drain(..).rev() {
            remove_any(&target);
            if let Some(backup) = backup
                && let Err(e) = fs::rename(&backup, &target)
            {
                result = Err(anyhow::Error::from(e).context(format!("无法恢复 {}", target.display())));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(os: &'static str, exe: &str) -> Env {
        Env {
            os,
            arch: "x86_64",
            exe: Some(PathBuf::from(exe)),
            appimage: None,
        }
    }

    #[test]
    fn detects_supported_installs() {
        let ok = |_: &Path| true;
        assert_eq!(
            detect(&env("windows", r"D:\tools\sub-adjust\sub-adjust.exe"), ok),
            Ok(Kind::Windows {
                dir: PathBuf::from(r"D:\tools\sub-adjust")
            })
        );
        let mac = detect(
            &env("macos", "/Applications/sub-adjust.app/Contents/MacOS/sub-adjust"),
            ok,
        )
        .unwrap();
        assert_eq!(mac.package_key(), "macos-x86_64");
        assert_eq!(
            mac.launch_path(),
            PathBuf::from("/Applications/sub-adjust.app/Contents/MacOS/sub-adjust")
        );
        let appimage = Env {
            appimage: Some(PathBuf::from("/home/u/Apps/sub-adjust.AppImage")),
            ..env("linux", "/tmp/.mount_xyz/usr/bin/sub-adjust")
        };
        let kind = detect(&appimage, ok).unwrap();
        assert_eq!(kind.package_key(), "linux-x86_64-appimage");
        assert_eq!(kind.launch_path(), PathBuf::from("/home/u/Apps/sub-adjust.AppImage"));
        let portable = detect(&env("linux", "/home/u/sub-adjust/sub-adjust"), ok).unwrap();
        assert_eq!(portable.package_key(), "linux-x86_64");
    }

    #[test]
    fn skips_installed_readonly_and_unsupported() {
        let ok = |_: &Path| true;
        for (os, exe) in [
            ("windows", r"C:\Program Files\sub-adjust\sub-adjust.exe"),
            ("windows", r"C:\Users\u\scoop\apps\sub-adjust\current\sub-adjust.exe"),
            ("linux", "/usr/bin/sub-adjust"),
            (
                "macos",
                "/private/var/folders/x/AppTranslocation/ABC/d/sub-adjust.app/Contents/MacOS/sub-adjust",
            ),
            ("macos", "/Volumes/sub-adjust/sub-adjust.app/Contents/MacOS/sub-adjust"),
            ("macos", "/Users/u/dev/target/debug/sub-adjust"),
            ("freebsd", "/home/u/sub-adjust"),
        ] {
            assert!(detect(&env(os, exe), ok).is_err(), "{os} {exe}");
        }
        assert!(
            detect(&env("windows", r"D:\tools\sub-adjust.exe"), |_| false).is_err(),
            "不可写"
        );
        let arm_windows = Env {
            arch: "aarch64",
            ..env("windows", r"D:\a\sub-adjust.exe")
        };
        assert!(detect(&arm_windows, ok).is_err());
    }

    #[test]
    fn appimage_anywhere_writable_is_updated() {
        let ok = |_: &Path| true;
        // AppImageLauncher 默认集成到 ~/Applications，Gear Lever 用 ~/AppImages
        for file in [
            "/home/u/Applications/sub-adjust_2.4.0_linux-x86_64_0123abcd.AppImage",
            "/home/u/AppImages/sub-adjust.appimage",
            "/opt/apps/sub-adjust.AppImage",
        ] {
            let env = Env {
                appimage: Some(PathBuf::from(file)),
                ..env("linux", "/tmp/.mount_xyz/usr/bin/sub-adjust")
            };
            assert!(detect(&env, ok).is_ok(), "{file}");
            assert!(detect(&env, |_| false).is_err(), "{file} 不可写");
        }
        // 解压版放在名为 Applications 的目录也照常更新（只有 macOS 才把它当安装位置）
        assert!(detect(&env("linux", "/home/u/Applications/sub-adjust/sub-adjust"), ok).is_ok());
        assert!(detect(&env("linux", "/home/u/Applications/sub-adjust"), ok).is_ok());
    }

    #[test]
    fn renamed_portable_executables_are_skipped() {
        let ok = |_: &Path| true;
        let err = detect(&env("linux", "/home/u/bin/subadj"), ok).unwrap_err();
        assert!(err.contains("subadj"), "{err}");
        assert!(detect(&env("windows", r"D:\tools\字幕.exe"), ok).is_err());
        // 控制台版执行 update、大小写不同都算原来的名字
        for exe in [r"D:\tools\sub-adjust-cli.exe", r"D:\tools\Sub-Adjust.EXE"] {
            assert_eq!(
                detect(&env("windows", exe), ok),
                Ok(Kind::Windows {
                    dir: PathBuf::from(r"D:\tools")
                }),
                "{exe}"
            );
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sub-adjust-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn payload(dir: &Path, files: &[(&str, &[u8])]) -> PathBuf {
        let path = dir.join("payload.tar.gz");
        let gz = flate2::write::GzEncoder::new(fs::File::create(&path).unwrap(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for (name, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, name, *data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
        path
    }

    #[test]
    fn apply_commit_and_rollback() {
        let root = temp("apply");
        let install = root.join("app");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join("sub-adjust.exe"), b"old gui").unwrap();
        fs::write(install.join("sub-adjust-cli.exe"), b"old cli").unwrap();
        let kind = Kind::Windows { dir: install.clone() };
        let pkg = payload(
            &root,
            &[("sub-adjust.exe", b"new gui"), ("sub-adjust-cli.exe", b"new cli")],
        );

        // 替换后回滚：恢复原样，不留备份
        let applied = stage(&pkg, &kind).unwrap().apply().unwrap();
        assert_eq!(fs::read(install.join("sub-adjust.exe")).unwrap(), b"new gui");
        assert_eq!(fs::read(install.join(".sub-adjust-cli.exe.old")).unwrap(), b"old cli");
        applied.rollback().unwrap();
        assert_eq!(fs::read(install.join("sub-adjust.exe")).unwrap(), b"old gui");
        assert_eq!(fs::read(install.join("sub-adjust-cli.exe")).unwrap(), b"old cli");
        assert!(!install.join(".sub-adjust.exe.old").exists());

        // 替换后确认：删除备份与临时目录
        stage(&pkg, &kind).unwrap().apply().unwrap().commit();
        assert_eq!(fs::read(install.join("sub-adjust-cli.exe")).unwrap(), b"new cli");
        let mut left: Vec<_> = fs::read_dir(&install)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["sub-adjust-cli.exe", "sub-adjust.exe"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn incomplete_payload_is_rejected_without_touching_files() {
        let root = temp("incomplete");
        fs::write(root.join("sub-adjust.exe"), b"old").unwrap();
        let kind = Kind::Windows { dir: root.clone() };
        let pkg = payload(&root, &[("sub-adjust.exe", b"new")]);
        assert!(stage(&pkg, &kind).is_err());
        assert_eq!(fs::read(root.join("sub-adjust.exe")).unwrap(), b"old");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn replaces_directory_bundles() {
        let root = temp("bundle");
        let bundle = root.join("sub-adjust.app");
        fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        fs::write(bundle.join("Contents/MacOS/sub-adjust"), b"old").unwrap();
        let kind = Kind::MacApp {
            bundle: bundle.clone(),
            arch: "aarch64",
        };
        let pkg = payload(&root, &[("sub-adjust.app/Contents/MacOS/sub-adjust", b"new")]);
        let applied = stage(&pkg, &kind).unwrap().apply().unwrap();
        assert_eq!(fs::read(kind.launch_path()).unwrap(), b"new");
        applied.rollback().unwrap();
        assert_eq!(fs::read(kind.launch_path()).unwrap(), b"old");
        stage(&pkg, &kind).unwrap().apply().unwrap().commit();
        assert!(!root.join(".sub-adjust.app.old").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
