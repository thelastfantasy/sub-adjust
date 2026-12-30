//! sub-adjust 程序本体：命令行、图形界面与批处理任务。
//!
//! 产物为两个可执行文件：
//! - `sub-adjust`：主程序。Windows 下为 GUI 子系统，双击不会出现控制台窗口。
//! - `sub-adjust-cli`：控制台程序，Windows 下在 cmd / PowerShell 中使用，
//!   终端会正常等待，输出与退出码都符合预期。

pub mod changelog;
pub mod cli;
pub mod gui;
pub mod jobs;
pub mod update;

/// 执行命令行模式，出错时打印错误并以非零状态退出。
pub fn run_cli(cli: cli::Cli) {
    if let Err(e) = cli::run(cli) {
        eprintln!("错误: {e:#}");
        std::process::exit(1);
    }
}
