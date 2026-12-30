//! Linux 上的字体。
//!
//! - 程序内置只含界面用字的 Noto Sans CJK SC / Noto Sans Mono CJK SC 子集（`assets/fonts`，由
//!   `dev/subset-font.sh` 生成），作为最终回退：系统一个字体都没有时界面也能显示，不会因找不到字体而崩溃。
//! - 系统没有中文字体时（文件名、更新说明等不在子集里的字会显示为方框），在侧边栏提示下载完整的
//!   Noto Sans CJK SC 到 `~/.local/share/fonts`，下载后立即生效。可以选"不再提示"。
//!
//! Windows 与 macOS 一定带有中文字体，这个模块只在 Linux 上编译。

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Hsla, SharedString, Window, div, font, px};

use super::workdir;
use crate::update;

/// 内置界面字体的字族名（子集化时改名，以免和系统里完整的 Noto 字体混淆）。
pub const UI_FAMILY: &str = "Sub Adjust UI";
pub const UI_MONO_FAMILY: &str = "Sub Adjust UI Mono";
const UI_FONT: &[u8] = include_bytes!("../../../../assets/fonts/SubAdjustUI-Regular.otf");
const UI_MONO_FONT: &[u8] = include_bytes!("../../../../assets/fonts/SubAdjustUIMono-Regular.otf");
/// 用来判断系统有没有中文字体的文字。
const PROBE: &str = "字幕工具箱时间轴调整";
const DISMISSED_FILE: &str = "font-prompt-dismissed";

/// gpui 找不到字体时依次尝试的字族（`gpui::TextSystem` 的 fallback_font_stack，`.ZedSans` 指 IBM Plex Sans）。
/// 系统里一个都没有时，gpui-component 初始化主题时解析等宽字体就会 panic。
const GPUI_FALLBACKS: &[&str] = &[
    "Lilex",
    "IBM Plex Sans",
    "Helvetica",
    "Segoe UI",
    "Ubuntu",
    "Adwaita Sans",
    "Cantarell",
    "Noto Sans",
    "DejaVu Sans",
    "Arial",
];
/// 系统没有任何可回退的字体时，内置字体以这个字族名再注册一份，让 gpui 的回退能找到它。
const EMERGENCY_ALIAS: &str = "IBM Plex Sans";

/// 注册内置字体。在 `gpui_kit::init` 之前调用，返回系统原有的字族，交给 [`apply_theme_fallback`]。
pub fn install_fallback(cx: &mut App) -> Vec<String> {
    let system = cx.text_system().all_font_names();
    let mut fonts = vec![Cow::Borrowed(UI_FONT), Cow::Borrowed(UI_MONO_FONT)];
    if !system.iter().any(|name| GPUI_FALLBACKS.contains(&name.as_str())) {
        log::warn!("系统中没有可用的字体，使用内置字体");
        match with_family_name(UI_FONT, EMERGENCY_ALIAS) {
            Some(alias) => fonts.push(Cow::Owned(alias)),
            None => log::error!("无法生成回退字体"),
        }
    }
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        log::error!("无法加载内置字体：{e:#}");
    }
    let has_cjk = system_has_cjk(&system, cx);
    SYSTEM_HAS_CJK.store(has_cjk, Ordering::Relaxed);
    if !has_cjk {
        log::info!("系统中没有中文字体");
    }
    system
}

/// 系统是否有中文字体（不算内置的子集），由 [`install_fallback`] 检测。
static SYSTEM_HAS_CJK: AtomicBool = AtomicBool::new(true);

/// 逐个检查系统字族能否显示 [`PROBE`]，名字像中文字体的先查（通常第一个就命中）。
/// 在注册内置字体之后调用：此时解析任何字族都不会 panic；解析结果与一个不存在的字族相同，说明这个字族加载不了。
fn system_has_cjk(system: &[String], cx: &App) -> bool {
    const HINTS: &[&str] = &[
        "CJK",
        "Han Sans",
        "Han Serif",
        "WenQuanYi",
        "WenKai",
        "Sarasa",
        "Fallback",
        "AR PL",
        "Hei",
        "Song",
        "Kai",
        "Ming",
        "SC",
        "TC",
        " JP",
        " KR",
        "HarmonyOS",
        "MiSans",
    ];
    let text_system = cx.text_system();
    let missing = text_system.resolve_font(&font("sub-adjust-font-that-does-not-exist"));
    let mut families: Vec<&String> = system.iter().filter(|name| !is_bundled(name)).collect();
    families.sort_by_key(|name| !HINTS.iter().any(|hint| name.contains(hint)));
    families.into_iter().any(|name| {
        let id = text_system.resolve_font(&font(SharedString::from(name.clone())));
        id != missing && PROBE.chars().all(|c| text_system.advance(id, px(16.), c).is_ok())
    })
}

/// 主题里的界面字体、等宽字体在系统里不存在时改用内置字体。在 `gpui_kit::init` 之后调用。
pub fn apply_theme_fallback(system: &[String], cx: &mut App) {
    let installed = |family: &str| system.iter().any(|name| name == family);
    let can_fall_back = GPUI_FALLBACKS.iter().any(|f| installed(f));
    let theme = Theme::global_mut(cx);
    // 界面字体（默认 .SystemUIFont）由 gpui 回退到系统字体即可，只在无可回退时改用内置字体
    if !installed(&theme.font_family) && !can_fall_back {
        theme.font_family = UI_FAMILY.into();
    }
    // 等宽字体回退到的是比例字体，改用内置的等宽字体
    if !installed(&theme.mono_font_family) {
        log::info!("系统中没有字体 {}，改用内置的 {UI_MONO_FAMILY}", theme.mono_font_family);
        theme.mono_font_family = UI_MONO_FAMILY.into();
    }
}

/// 把字体的 `name` 表换成只含字族名 `family` 的新表（其他表原样保留），返回新的字体数据。
/// 新表追加在文件末尾，只改表目录中 `name` 一项的偏移与长度，表目录的顺序不变。
fn with_family_name(font: &[u8], family: &str) -> Option<Vec<u8>> {
    let u16_at = |i: usize| Some(u16::from_be_bytes(font.get(i..i + 2)?.try_into().ok()?));
    let num_tables = usize::from(u16_at(4)?);
    let record = (0..num_tables)
        .map(|i| 12 + 16 * i)
        .find(|&r| font.get(r..r + 4) == Some(b"name"))?;

    let postscript = format!("{}-Regular", family.replace(' ', ""));
    let strings: Vec<(u16, Vec<u8>)> = [(1, family.to_owned()), (2, "Regular".to_owned()), (6, postscript)]
        .into_iter()
        .map(|(id, text)| (id, text.encode_utf16().flat_map(u16::to_be_bytes).collect()))
        .collect();
    let mut table = Vec::new();
    let header_len = 6 + 12 * strings.len();
    for v in [0u16, strings.len() as u16, header_len as u16] {
        table.extend_from_slice(&v.to_be_bytes());
    }
    let mut offset = 0u16;
    for (id, bytes) in &strings {
        // Windows 平台、Unicode BMP、英语（美国）
        for v in [3u16, 1, 0x409, *id, bytes.len() as u16, offset] {
            table.extend_from_slice(&v.to_be_bytes());
        }
        offset += bytes.len() as u16;
    }
    for (_, bytes) in &strings {
        table.extend_from_slice(bytes);
    }

    let mut out = font.to_vec();
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    let table_offset = out.len() as u32;
    out.extend_from_slice(&table);
    out[record + 8..record + 12].copy_from_slice(&table_offset.to_be_bytes());
    out[record + 12..record + 16].copy_from_slice(&(table.len() as u32).to_be_bytes());
    Some(out)
}

fn is_bundled(family: &str) -> bool {
    [UI_FAMILY, UI_MONO_FAMILY, EMERGENCY_ALIAS].contains(&family)
}

fn dismissed() -> bool {
    workdir::config_dir().is_some_and(|d| d.join(DISMISSED_FILE).exists())
}

fn dismiss() {
    if let Some(dir) = workdir::config_dir() {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(DISMISSED_FILE), b"");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Missing,
    Downloading,
    Installed,
    Failed(String),
    Hidden,
}

/// 侧边栏中"缺少中文字体"的提示。
pub struct FontPrompt {
    state: State,
}

impl FontPrompt {
    /// 系统缺少中文字体且用户没有选过"不再提示"时创建提示。
    pub fn new_if_needed(cx: &mut App) -> Option<gpui_kit::Entity<Self>> {
        if SYSTEM_HAS_CJK.load(Ordering::Relaxed) || dismissed() {
            return None;
        }
        Some(cx.new(|_| Self { state: State::Missing }))
    }

    fn download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state == State::Downloading {
            return;
        }
        self.state = State::Downloading;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = super::blocking(cx, update::font::download_cjk_font)
                .await
                .unwrap_or_else(|| Err(anyhow::anyhow!("下载线程意外退出")));
            let installed = result.and_then(|path| Ok(std::fs::read(&path)?));
            let _ = this.update_in(cx, |this, window, cx| {
                match installed.and_then(|bytes| cx.text_system().add_fonts(vec![Cow::Owned(bytes)])) {
                    Ok(()) => {
                        log::info!("中文字体已安装");
                        this.state = State::Installed;
                        window.refresh();
                    }
                    Err(e) => {
                        log::warn!("中文字体下载失败：{e:#}");
                        this.state = State::Failed(format!("{e:#}"));
                    }
                }
                cx.notify();
            });
            if matches!(this.read_with(cx, |this, _| this.state.clone()), Ok(State::Installed)) {
                cx.background_executor().timer(Duration::from_secs(6)).await;
                let _ = this.update(cx, |this, cx| {
                    this.state = State::Hidden;
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for FontPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let dot = |color: Hsla| div().size(px(6.)).flex_none().rounded_full().bg(color);
        let row = |color: Hsla, label: gpui_kit::AnyElement| {
            h_flex().gap_1p5().child(dot(color)).child(label).into_any_element()
        };
        let text = |s: &'static str, color: Hsla| div().text_xs().text_color(color).child(s).into_any_element();
        let content = match &self.state {
            State::Hidden => return div().into_any_element(),
            State::Missing | State::Failed(_) => {
                let (label, color) = if self.state == State::Missing {
                    ("缺少中文字体，点击下载", theme.warning)
                } else {
                    ("字体下载失败，点击重试", theme.danger)
                };
                v_flex()
                    .items_start()
                    .gap_0p5()
                    .child(row(
                        color,
                        Button::new("font-download")
                            .link()
                            .xsmall()
                            .text_color(color)
                            .label(label)
                            .on_click(cx.listener(|this, _, window, cx| this.download(window, cx)))
                            .into_any_element(),
                    ))
                    .child(
                        Button::new("font-dismiss")
                            .link()
                            .xsmall()
                            .ml(px(12.))
                            .text_color(theme.muted_foreground)
                            .label("不再提示")
                            .on_click(cx.listener(|this, _, _, cx| {
                                dismiss();
                                this.state = State::Hidden;
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            State::Downloading => row(
                theme.muted_foreground,
                text("正在下载中文字体…", theme.muted_foreground),
            ),
            State::Installed => row(theme.success, text("中文字体已安装", theme.success)),
        };
        div().px(px(8.)).pb(px(6.)).child(content).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use super::*;

    /// 界面用字：各 crate 源码里字符串字面量中的非 ASCII 字符，以及命令行帮助（cli.rs 的文档注释）。
    /// `dev/subset-font.sh` 据此生成 `assets/fonts/ui-chars.txt`。
    fn ui_chars() -> BTreeSet<char> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut chars = BTreeSet::new();
        for dir in ["crates/sub-adjust/src", "crates/subtitle-core/src"] {
            for file in rust_files(&root.join(dir)) {
                let src = std::fs::read_to_string(&file).unwrap();
                literal_chars(&src, &mut chars);
                if file.ends_with("cli.rs") {
                    for line in src.lines().filter(|l| l.trim_start().starts_with("///")) {
                        chars.extend(line.chars().filter(|c| !c.is_ascii()));
                    }
                }
            }
        }
        chars
    }

    fn rust_files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.extend(rust_files(&path));
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
        out
    }

    /// 收集字符串与字符字面量中的非 ASCII 字符，跳过注释。
    fn literal_chars(src: &str, out: &mut BTreeSet<char>) {
        let s: Vec<char> = src.chars().collect();
        let at = |i: usize| s.get(i).copied().unwrap_or('\0');
        let mut i = 0;
        while i < s.len() {
            match (s[i], at(i + 1)) {
                ('/', '/') => {
                    while i < s.len() && s[i] != '\n' {
                        i += 1;
                    }
                }
                ('/', '*') => {
                    i += 2;
                    while i < s.len() && !(s[i] == '*' && at(i + 1) == '/') {
                        i += 1;
                    }
                    i += 2;
                }
                // 原始字符串 r"…"、r#"…"#
                ('r', '"' | '#') if i == 0 || !(s[i - 1].is_alphanumeric() || s[i - 1] == '_') => {
                    let mut j = i + 1;
                    let mut hashes = 0;
                    while at(j) == '#' {
                        hashes += 1;
                        j += 1;
                    }
                    if at(j) != '"' {
                        i += 1;
                        continue;
                    }
                    j += 1;
                    let close: String = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
                    let close: Vec<char> = close.chars().collect();
                    while j < s.len() && s[j..].iter().take(close.len()).ne(close.iter()) {
                        if !s[j].is_ascii() {
                            out.insert(s[j]);
                        }
                        j += 1;
                    }
                    i = j + close.len();
                }
                ('"', _) => {
                    i += 1;
                    while i < s.len() && s[i] != '"' {
                        if s[i] == '\\' {
                            i += 1;
                        } else if !s[i].is_ascii() {
                            out.insert(s[i]);
                        }
                        i += 1;
                    }
                    i += 1;
                }
                // 字符字面量 '字'（生命周期 'a 不处理）
                ('\'', c) if c != '\\' && at(i + 2) == '\'' => {
                    if !c.is_ascii() {
                        out.insert(c);
                    }
                    i += 3;
                }
                _ => i += 1,
            }
        }
    }

    fn subset_chars() -> BTreeSet<char> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/ui-chars.txt");
        std::fs::read_to_string(path)
            .unwrap()
            .chars()
            .filter(|&c| c != '\n' && c != '\r')
            .collect()
    }

    #[test]
    fn renames_font_family() {
        let data = with_family_name(UI_FONT, EMERGENCY_ALIAS).unwrap();
        let face = ttf_parser::Face::parse(&data, 0).unwrap();
        let family = face
            .names()
            .into_iter()
            .find(|n| n.name_id == ttf_parser::name_id::FAMILY)
            .and_then(|n| n.to_string());
        assert_eq!(family.as_deref(), Some(EMERGENCY_ALIAS));
        assert!(face.glyph_index('字').is_some());
    }

    #[test]
    fn scanner_skips_comments_and_reads_literals() {
        let mut chars = BTreeSet::new();
        literal_chars(
            "// 注释\nlet a = \"字幕\"; /* 块注释 */ let b = r#\"原始\"#; let c = '帧'; let d: &'static str = \"\\\"引\";",
            &mut chars,
        );
        assert_eq!(chars.into_iter().collect::<String>(), "原始字帧幕引");
    }

    /// 界面上的文字都在内置字体子集里。新增文案后运行 `dev/subset-font.sh` 重新生成。
    #[test]
    fn ui_text_is_in_bundled_font_subset() {
        let listed = subset_chars();
        let missing: String = ui_chars().into_iter().filter(|c| !listed.contains(c)).collect();
        assert!(
            missing.is_empty(),
            "这些字不在 assets/fonts/ui-chars.txt 中，请运行 dev/subset-font.sh 重新生成内置字体：{missing}"
        );
        for (name, data) in [("SubAdjustUI", UI_FONT), ("SubAdjustUIMono", UI_MONO_FONT)] {
            let face = ttf_parser::Face::parse(data, 0).unwrap();
            let missing: String = listed
                .iter()
                .copied()
                .chain((0x20u8..0x7f).map(char::from))
                .filter(|&c| face.glyph_index(c).is_none())
                .collect();
            assert!(missing.is_empty(), "{name} 缺少这些字：{missing}");
            let family = face
                .names()
                .into_iter()
                .find(|n| n.name_id == ttf_parser::name_id::FAMILY && n.is_unicode())
                .and_then(|n| n.to_string());
            assert_eq!(
                family.as_deref(),
                Some(if name.ends_with("Mono") {
                    UI_MONO_FAMILY
                } else {
                    UI_FAMILY
                })
            );
        }
    }

    /// 源码里没有、但界面（如用户输入、更新说明）常用的全角标点与符号。
    const EXTRA_CHARS: &str = "，。、；：？！“”‘’（）【】《》「」『』…—～·×÷→←↑↓✓•　";

    /// 由 `dev/subset-font.sh` 调用：写出界面用字。
    #[test]
    #[ignore]
    fn write_ui_chars() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/ui-chars.txt");
        let mut chars = ui_chars();
        chars.extend(EXTRA_CHARS.chars());
        let text: String = chars.into_iter().collect();
        std::fs::write(path, text + "\n").unwrap();
    }
}
