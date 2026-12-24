// Windows 下以 GUI 子系统编译，双击运行时不弹出控制台窗口；命令行模式再附加到父进程的控制台。
#![cfg_attr(windows, windows_subsystem = "windows")]

mod cli;
mod gui;
mod jobs;

use clap::Parser as _;

fn main() {
    #[cfg(windows)]
    attach_parent_console();

    env_logger::init();
    let cli = cli::Cli::parse();
    if cli.wants_gui() {
        gui::run();
        return;
    }
    if let Err(e) = cli::run(cli) {
        eprintln!("错误: {e:#}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // 从终端启动时复用该终端输出；双击启动时没有父控制台，调用失败也无妨。
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
