//! 自动更新重启时保存 / 恢复的界面状态：窗口位置与大小、当前页面、各页的目录、勾选与输入内容。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::selection::SelectionState;
use crate::update;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub window: Option<WindowState>,
    pub page: usize,
    pub adjust: AdjustState,
    pub convert: ConvertState,
    pub fps: FpsState,
    /// 更新到的版本的更新内容，新窗口据此显示"已更新到 x.y.z"。
    #[serde(default)]
    pub update_notes: Option<String>,
}

/// 窗口位置与大小（逻辑像素）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdjustState {
    pub dir: PathBuf,
    pub selection: SelectionState,
    /// 带符号的偏移量：正数延后，负数提前。
    pub offset: String,
    /// 旧版本（2.4.0 及以前）的方向选项：`true` 表示提前，此时 `offset` 是正数。
    /// 现在总是写 `false`，读取时仍按它换算，兼容从旧版本更新后的恢复。
    #[serde(default)]
    pub advance: bool,
    pub layers: String,
    pub styles: String,
    pub skip_comments: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConvertState {
    pub dir: PathBuf,
    pub selection: SelectionState,
    pub template: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FpsState {
    pub selection: SelectionState,
    pub source: String,
    pub target: String,
}

/// 写入临时文件，路径通过环境变量交给新进程。
pub fn save(snapshot: &Snapshot) -> Option<PathBuf> {
    let path = std::env::temp_dir().join(format!("sub-adjust-restore-{}.json", std::process::id()));
    std::fs::write(&path, serde_json::to_vec(snapshot).ok()?).ok()?;
    Some(path)
}

/// 读取并删除上一个进程留下的状态。
pub fn take() -> Option<Snapshot> {
    let path = PathBuf::from(std::env::var_os(update::RESTORE_ENV)?);
    // SAFETY: 在主线程启动阶段调用，此时没有其他线程读取环境变量
    unsafe { std::env::remove_var(update::RESTORE_ENV) };
    let bytes = std::fs::read(&path).ok();
    let _ = std::fs::remove_file(&path);
    serde_json::from_slice(&bytes?).ok()
}
