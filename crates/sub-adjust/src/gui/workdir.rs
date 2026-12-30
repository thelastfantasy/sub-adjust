//! 默认工作目录的选择与"上次使用的目录"的保存。
//!
//! 便携使用（程序放到哪就处理哪）与安装使用（/Applications、/usr 等）的期望不同：
//! 1. 当前目录有意义时用当前目录：终端中启动、Windows 双击 exe（当前目录即 exe 所在目录）；
//! 2. 便携程序用程序所在目录：放在普通文件夹中的 `.app`、AppImage 文件；
//! 3. 安装版用上次使用的目录，没有则用"下载"文件夹（Linux 为主目录）。

use std::path::{Path, PathBuf};

/// 选择默认目录所需的环境信息，便于测试。
#[derive(Debug, Default)]
struct Env {
    cwd: Option<PathBuf>,
    exe: Option<PathBuf>,
    /// AppImage 运行时提供的 `$APPIMAGE`（AppImage 文件本身的路径）。
    appimage: Option<PathBuf>,
    home: Option<PathBuf>,
    last_dir: Option<PathBuf>,
}

pub fn initial_dir() -> PathBuf {
    let env = Env {
        cwd: std::env::current_dir().ok(),
        exe: std::env::current_exe().ok(),
        appimage: std::env::var_os("APPIMAGE").map(PathBuf::from),
        home: home_dir(),
        last_dir: load_last_dir(),
    };
    choose(&env, |p| p.is_dir())
}

fn choose(env: &Env, exists: impl Fn(&Path) -> bool) -> PathBuf {
    if let Some(cwd) = &env.cwd
        && cwd.parent().is_some()
        && Some(cwd) != env.home.as_ref()
        && !is_installed_location(cwd)
    {
        return cwd.clone();
    }
    if let Some(dir) = portable_dir(env) {
        return dir;
    }
    if let Some(dir) = env.last_dir.as_ref().filter(|d| exists(d)) {
        return dir.clone();
    }
    let home = env.home.clone().unwrap_or_else(|| PathBuf::from("."));
    let downloads = home.join("Downloads");
    if !cfg!(target_os = "linux") && exists(&downloads) {
        downloads
    } else {
        home
    }
}

/// 便携程序所在的目录；安装版返回 `None`。
fn portable_dir(env: &Env) -> Option<PathBuf> {
    if let Some(appimage) = &env.appimage {
        return appimage.parent().map(Path::to_path_buf);
    }
    let exe = env.exe.as_ref()?;
    let dir = match exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")) {
        Some(app) => app.parent()?,
        None => exe.parent()?,
    };
    (!is_installed_location(dir)).then(|| dir.to_path_buf())
}

/// 是否为安装目录（而非用户自己放置程序的文件夹）。
pub(crate) fn is_installed_location(dir: &Path) -> bool {
    is_installed_location_on(dir, std::env::consts::OS)
}

/// [`is_installed_location`] 的实现，`os` 取 `std::env::consts::OS` 的值。
/// 按字符串判断，同时兼容 `/` 与 `\` 分隔符，便于在任意平台上测试。
pub(crate) fn is_installed_location_on(dir: &Path, os: &str) -> bool {
    let s = dir.to_string_lossy();
    let unix = ["/Applications", "/usr", "/opt", "/System"]
        .iter()
        .any(|p| s == *p || s.starts_with(&format!("{p}/")));
    let parts: Vec<String> = s.split(['/', '\\']).map(str::to_lowercase).collect();
    let windows = parts
        .iter()
        .any(|p| matches!(p.as_str(), "program files" | "program files (x86)" | "windowsapps"))
        || parts.windows(2).any(|w| w[0] == "scoop" && w[1] == "apps");
    // macOS 的 ~/Applications 是安装位置；Linux 上同名目录是 AppImageLauncher 等放 AppImage 的地方，不算
    let mac_user_apps = os == "macos" && parts.last().is_some_and(|p| p == "applications");
    unix || windows || mac_user_apps
}

pub(crate) fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// 保存设置的目录：Windows 为 `%APPDATA%\sub-adjust`，macOS 为 `~/Library/Application Support/sub-adjust`，
/// 其他系统为 `$XDG_CONFIG_HOME/sub-adjust`（默认 `~/.config/sub-adjust`）。
pub(crate) fn config_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home_dir().map(|h| h.join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join(".config")))
    };
    Some(base?.join("sub-adjust"))
}

fn state_file() -> Option<PathBuf> {
    Some(config_dir()?.join("last_dir"))
}

fn load_last_dir() -> Option<PathBuf> {
    let text = std::fs::read_to_string(state_file()?).ok()?;
    Some(PathBuf::from(text.trim())).filter(|p| !p.as_os_str().is_empty())
}

/// 保存用户选择的目录，供安装版下次启动时使用。失败时静默忽略。
pub fn save_last_dir(dir: &Path) {
    let Some(file) = state_file() else { return };
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(file, dir.to_string_lossy().as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<PathBuf> {
        Some(PathBuf::from(s))
    }

    fn pick(env: Env) -> PathBuf {
        choose(&env, |_| true)
    }

    /// 没有可用的上次目录时的回退值：Linux 为主目录，其他平台为"下载"文件夹。
    fn fallback(home: &str) -> PathBuf {
        let home = PathBuf::from(home);
        if cfg!(target_os = "linux") {
            home
        } else {
            home.join("Downloads")
        }
    }

    #[test]
    fn terminal_uses_cwd() {
        let env = Env {
            cwd: p("/home/u/subs"),
            exe: p("/usr/bin/sub-adjust"),
            home: p("/home/u"),
            ..Default::default()
        };
        assert_eq!(pick(env), PathBuf::from("/home/u/subs"));
    }

    #[test]
    fn portable_app_bundle_uses_its_folder() {
        let env = Env {
            cwd: p("/"),
            exe: p("/Users/u/Movies/subs/sub-adjust.app/Contents/MacOS/sub-adjust"),
            home: p("/Users/u"),
            ..Default::default()
        };
        assert_eq!(pick(env), PathBuf::from("/Users/u/Movies/subs"));
    }

    #[test]
    fn installed_app_uses_last_dir_then_fallback() {
        let installed = || Env {
            cwd: p("/"),
            exe: p("/Applications/sub-adjust.app/Contents/MacOS/sub-adjust"),
            home: p("/Users/u"),
            ..Default::default()
        };
        assert_eq!(
            pick(Env {
                last_dir: p("/Users/u/anime"),
                ..installed()
            }),
            PathBuf::from("/Users/u/anime")
        );
        let fallback = pick(installed());
        if cfg!(target_os = "linux") {
            assert_eq!(fallback, PathBuf::from("/Users/u"));
        } else {
            assert_eq!(fallback, PathBuf::from("/Users/u/Downloads"));
        }
    }

    #[test]
    fn user_applications_folder_is_installed_only_on_macos() {
        assert!(is_installed_location_on(Path::new("/Users/u/Applications"), "macos"));
        assert!(!is_installed_location_on(Path::new("/home/u/Applications"), "linux"));
        assert!(is_installed_location_on(Path::new("/opt/sub-adjust"), "linux"));
    }

    #[test]
    fn appimage_uses_its_folder() {
        let env = Env {
            cwd: p("/home/u"),
            exe: p("/tmp/.mount_subadjXYZ/usr/bin/sub-adjust"),
            appimage: p("/home/u/subs/sub-adjust.AppImage"),
            home: p("/home/u"),
            ..Default::default()
        };
        assert_eq!(pick(env), PathBuf::from("/home/u/subs"));
    }

    #[test]
    fn deb_install_from_menu_uses_last_dir() {
        let env = Env {
            cwd: p("/home/u"),
            exe: p("/usr/bin/sub-adjust"),
            home: p("/home/u"),
            last_dir: p("/home/u/anime"),
            ..Default::default()
        };
        assert_eq!(pick(env), PathBuf::from("/home/u/anime"));
    }

    #[test]
    fn stale_last_dir_is_ignored() {
        let env = Env {
            cwd: p("/"),
            exe: p("/usr/bin/sub-adjust"),
            home: p("/home/u"),
            last_dir: p("/gone"),
            ..Default::default()
        };
        assert_eq!(choose(&env, |d| d != Path::new("/gone")), fallback("/home/u"));
    }

    #[test]
    fn windows_portable_folder_uses_cwd() {
        let env = Env {
            cwd: p(r"D:\anime\subs"),
            exe: p(r"D:\anime\subs\sub-adjust.exe"),
            home: p(r"C:\Users\u"),
            ..Default::default()
        };
        assert_eq!(pick(env), PathBuf::from(r"D:\anime\subs"));
    }

    #[test]
    fn windows_installed_locations_are_not_workdirs() {
        for dir in [
            r"C:\Program Files\sub-adjust",
            r"C:\Users\u\scoop\apps\sub-adjust\current",
        ] {
            let env = Env {
                cwd: p(dir),
                exe: Some(PathBuf::from(dir).join("sub-adjust.exe")),
                home: p(r"C:\Users\u"),
                ..Default::default()
            };
            assert_eq!(pick(env), fallback(r"C:\Users\u"), "{dir}");
        }
    }
}
