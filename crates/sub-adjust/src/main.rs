// Windows 下以 GUI 子系统编译，双击运行时不弹出控制台窗口。
#![cfg_attr(windows, windows_subsystem = "windows")]

use sub_adjust::{cli, gui};

fn main() {
    env_logger::init();
    let cli = cli::Cli::parse_args();
    if cli.wants_gui() {
        gui::run();
        return;
    }
    // 直接带参数调用 sub-adjust.exe 时（例如在脚本中写了完整文件名），借用父进程的控制台输出。
    // 终端里的日常使用会走 sub-adjust.com，见 bin/sub-adjust-cli.rs。
    #[cfg(windows)]
    attach_parent_console();
    sub_adjust::run_cli(cli);
}

#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // 双击启动时没有父控制台，调用失败也无妨。
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
