//! 按字幕格式过滤的文件选择框。
//!
//! GPUI 的 `prompt_for_paths` 不支持文件类型过滤（Linux 的 portal 请求、macOS 的 NSOpenPanel、
//! Windows 的 IFileOpenDialog 都没有设置过滤器），所以选择字幕文件时改用 rfd。
//! 选择目录仍用 GPUI（目录不需要过滤）。

use std::path::PathBuf;

use gpui_kit::Window;
use subtitle_core::Format;

/// 弹出多选的字幕文件选择框，用户取消时返回 `None`。
pub fn pick_subtitles(title: &str, window: &Window) -> impl Future<Output = Option<Vec<PathBuf>>> + use<> {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_parent(window)
        .add_filter(filter_name(), &filter_patterns());
    // macOS 的打开面板没有过滤器下拉框，rfd 会把所有过滤器的扩展名合并成一个允许列表，
    // 加上"所有文件"反而会让过滤失效，所以只在 Linux / Windows 提供
    if !cfg!(target_os = "macos") {
        dialog = dialog.add_filter("所有文件", &["*"]);
    }
    async move {
        let files = dialog.pick_files().await?;
        Some(files.into_iter().map(PathBuf::from).collect())
    }
}

/// 过滤器名称，例如"字幕文件 (*.ass, *.srt, *.ssa)"。
fn filter_name() -> String {
    let globs: Vec<String> = sorted_extensions().iter().map(|ext| format!("*.{ext}")).collect();
    format!("字幕文件 ({})", globs.join(", "))
}

/// 传给 rfd 的扩展名。
///
/// Linux 的 portal 按 glob 匹配且区分大小写，所以写成 `[aA][sS][sS]` 这样的形式（rfd 会拼成
/// `*.[aA][sS][sS]`），让 `EP01.ASS` 也能显示；Windows、macOS 本身不区分大小写，直接用扩展名。
fn filter_patterns() -> Vec<String> {
    sorted_extensions()
        .into_iter()
        .map(|ext| {
            if cfg!(any(target_os = "windows", target_os = "macos")) {
                ext.to_string()
            } else {
                case_insensitive_glob(ext)
            }
        })
        .collect()
}

fn sorted_extensions() -> Vec<&'static str> {
    let mut exts = Format::EXTENSIONS.to_vec();
    exts.sort_unstable();
    exts
}

/// `ass` → `[aA][sS][sS]`；非字母字符原样保留。
fn case_insensitive_glob(ext: &str) -> String {
    ext.chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                c.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_name_lists_all_formats() {
        assert_eq!(filter_name(), "字幕文件 (*.ass, *.srt, *.ssa)");
    }

    #[test]
    fn case_insensitive_glob_covers_both_cases() {
        assert_eq!(case_insensitive_glob("ass"), "[aA][sS][sS]");
        assert_eq!(case_insensitive_glob("mp4"), "[mM][pP]4");
    }

    #[test]
    fn patterns_match_every_format() {
        let patterns = filter_patterns();
        assert_eq!(patterns.len(), Format::EXTENSIONS.len());
        if cfg!(target_os = "linux") {
            assert_eq!(patterns, ["[aA][sS][sS]", "[sS][rR][tT]", "[sS][sS][aA]"]);
        }
    }
}
