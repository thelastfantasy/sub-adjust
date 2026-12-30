//! 图形后端的选择与初始化失败时的提示。
//!
//! gpui 在 Linux 上用 wgpu，按 Vulkan、OpenGL（EGL）的顺序挑选显卡。没有可用的硬件显卡时会用
//! Mesa 的软件渲染：Mesa 24 之前的 lavapipe（软件 Vulkan）在这里画出来是全黑的，而同样是软件渲染的
//! llvmpipe OpenGL 正常。常见于没开 3D 加速的虚拟机、远程桌面上的 Ubuntu 22.04 / Debian 12。
//!
//! - 环境变量 `SUB_ADJUST_RENDERER=gl` 强制用 OpenGL，`=vulkan` 关闭下面的自动切换。
//! - 自动：窗口打开后发现用的是旧版 lavapipe，就以 OpenGL 模式重新启动一次。

use std::ffi::OsString;

/// 选择图形后端的环境变量：`gl` 或 `vulkan`。
pub const RENDERER_ENV: &str = "SUB_ADJUST_RENDERER";
/// Vulkan 加载器读取的驱动清单路径；指向不存在的文件即可让它找不到任何 Vulkan 驱动，wgpu 随之改用 OpenGL。
const VULKAN_DRIVER_ENVS: [&str; 2] = ["VK_ICD_FILENAMES", "VK_DRIVER_FILES"];
const NO_VULKAN_DRIVER: &str = "/nonexistent/sub-adjust-force-gl.json";
/// lavapipe 从这个版本起能正常显示。
const FIXED_MESA_MAJOR: u32 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renderer {
    Auto,
    Gl,
    Vulkan,
}

impl Renderer {
    pub fn from_env() -> Self {
        parse(std::env::var(RENDERER_ENV).ok().as_deref())
    }
}

fn parse(value: Option<&str>) -> Renderer {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("gl" | "opengl" | "gles" | "egl") => Renderer::Gl,
        Some("vulkan" | "vk") => Renderer::Vulkan,
        _ => Renderer::Auto,
    }
}

/// 在启动 gpui 之前调用：强制 OpenGL 时让 Vulkan 加载器找不到驱动。
/// 返回原来的环境变量值，窗口创建后用 [`restore_env`] 恢复，以免影响从这里打开的浏览器等程序。
pub fn apply_env() -> Vec<(&'static str, Option<OsString>)> {
    if !cfg!(target_os = "linux") || Renderer::from_env() != Renderer::Gl {
        return Vec::new();
    }
    log::info!("{RENDERER_ENV}=gl：使用 OpenGL 渲染");
    VULKAN_DRIVER_ENVS
        .iter()
        .map(|&name| {
            let old = std::env::var_os(name);
            // SAFETY: 在 main 线程启动 gpui 之前调用，此时没有其他线程读取环境变量
            unsafe { std::env::set_var(name, NO_VULKAN_DRIVER) };
            (name, old)
        })
        .collect()
}

/// 恢复 [`apply_env`] 改过的环境变量。在主线程、窗口创建之后调用。
pub fn restore_env(saved: Vec<(&'static str, Option<OsString>)>) {
    for (name, old) in saved {
        // SAFETY: 在主线程调用，gpui 只在创建窗口时读取这些变量
        unsafe {
            match old {
                Some(v) => std::env::set_var(name, v),
                None => std::env::remove_var(name),
            }
        }
    }
}

/// 是否为显示有问题的旧版 lavapipe（软件 Vulkan）。
/// `driver_info` 形如 `Mesa 23.2.1-1ubuntu3.1~22.04.4 (LLVM 15.0.7)`。
pub fn is_broken_software_vulkan(software: bool, driver_name: &str, driver_info: &str) -> bool {
    software && driver_name == "llvmpipe" && mesa_major(driver_info).is_some_and(|v| v < FIXED_MESA_MAJOR)
}

fn mesa_major(driver_info: &str) -> Option<u32> {
    let rest = &driver_info[driver_info.find("Mesa ")? + 5..];
    rest.split('.').next()?.parse().ok()
}

/// 以 OpenGL 模式重新启动自己。成功启动后返回 `true`，调用方随即退出。
pub fn relaunch_with_gl() -> bool {
    // AppImage 中的程序在挂载点里，旧进程退出后就不存在了，要从 AppImage 文件启动
    let program = std::env::var_os("APPIMAGE")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    let Some(program) = program else { return false };
    let mut cmd = std::process::Command::new(&program);
    cmd.args(std::env::args_os().skip(1)).env(RENDERER_ENV, "gl");
    match cmd.spawn() {
        Ok(_) => true,
        Err(e) => {
            log::warn!("无法以 OpenGL 模式重新启动 {}：{e}", program.display());
            false
        }
    }
}

/// 图形界面无法启动时的说明（命令行与对话框共用）。
pub fn failure_message(error: &str) -> String {
    let mut message = format!("sub-adjust 无法打开窗口：{error}\n\n");
    if cfg!(target_os = "linux") {
        message.push_str(
            "请确认已安装显卡驱动（Vulkan 或 OpenGL/EGL），例如：\n\
             · Debian / Ubuntu：sudo apt install mesa-vulkan-drivers libegl-mesa0\n\
             · Fedora：sudo dnf install mesa-vulkan-drivers mesa-libEGL\n\
             · Arch：sudo pacman -S vulkan-swrast mesa\n\
             显示不正常时可以试试强制 OpenGL：SUB_ADJUST_RENDERER=gl sub-adjust\n\n",
        );
    }
    message.push_str("不用图形界面也可以用命令行处理字幕，见 sub-adjust --help");
    message
}

/// 打印到标准错误，并尽量弹出对话框（Linux 上依次尝试 zenity、kdialog）。
pub fn report_failure(error: &str) {
    let message = failure_message(error);
    eprintln!("{message}");
    if cfg!(target_os = "linux") {
        let title = "sub-adjust 无法启动";
        let dialogs: [(&str, Vec<&str>); 2] = [
            (
                "zenity",
                vec!["--error", "--no-wrap", "--title", title, "--text", &message],
            ),
            ("kdialog", vec!["--title", title, "--error", &message]),
        ];
        for (program, args) in dialogs {
            if std::process::Command::new(program).args(&args).status().is_ok() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_renderer_env() {
        assert_eq!(parse(None), Renderer::Auto);
        assert_eq!(parse(Some("GL")), Renderer::Gl);
        assert_eq!(parse(Some(" opengl ")), Renderer::Gl);
        assert_eq!(parse(Some("vulkan")), Renderer::Vulkan);
        assert_eq!(parse(Some("auto")), Renderer::Auto);
    }

    #[test]
    fn detects_old_lavapipe_only() {
        let old = "Mesa 23.2.1-1ubuntu3.1~22.04.4 (LLVM 15.0.7)";
        assert!(is_broken_software_vulkan(true, "llvmpipe", old));
        assert!(is_broken_software_vulkan(true, "llvmpipe", "Mesa 22.3.6 (LLVM 15.0.6)"));
        assert!(!is_broken_software_vulkan(
            true,
            "llvmpipe",
            "Mesa 25.0.7-0ubuntu0.24.04.2 (LLVM 20.1.2)"
        ));
        // 硬件显卡、OpenGL 的 llvmpipe（driver_name 不是 llvmpipe）不切换
        assert!(!is_broken_software_vulkan(false, "radv", "Mesa 23.2.1"));
        assert!(!is_broken_software_vulkan(true, "", "4.5 (Core Profile) Mesa 23.2.1"));
        assert!(!is_broken_software_vulkan(true, "llvmpipe", "unknown"));
    }

    #[test]
    fn failure_message_mentions_cli() {
        assert!(failure_message("x").contains("sub-adjust --help"));
    }
}
