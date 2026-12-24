//! 控制台版入口。Windows 发布包中改名为 `sub-adjust.com`，与 GUI 版 `sub-adjust.exe` 并列：
//! 在终端输入 `sub-adjust` 时优先运行本程序，终端会等待其结束并显示输出。
//! 不带参数（或 `gui` 子命令）时在后台启动 GUI 版并立即返回，不占用终端。

use std::path::PathBuf;
use std::process::{Command, Stdio};

use sub_adjust::cli;

fn main() {
    env_logger::init();
    let cli = cli::Cli::parse_args();
    if cli.wants_gui() {
        if let Err(e) = launch_gui() {
            eprintln!("错误: 无法启动图形界面: {e}");
            std::process::exit(1);
        }
        return;
    }
    sub_adjust::run_cli(cli);
}

/// 同目录下的 GUI 版程序。
fn gui_executable() -> std::io::Result<PathBuf> {
    let name = if cfg!(windows) { "sub-adjust.exe" } else { "sub-adjust" };
    Ok(std::env::current_exe()?.with_file_name(name))
}

fn launch_gui() -> std::io::Result<()> {
    let exe = gui_executable()?;
    if !exe.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("找不到 {}", exe.display()),
        ));
    }
    Command::new(exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}
