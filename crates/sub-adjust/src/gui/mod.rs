//! 图形界面：左侧导航，右侧为三个功能页。
//!
//! 每个页面由 [`page`] 组织为"标题 → 分组内容 → 底部操作栏"。

mod adjust;
mod convert;
mod fps;
mod workdir;

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::sidebar::{Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Entity, ExternalPaths, PathPromptOptions, SharedString, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use subtitle_core::Format;

use crate::jobs::{self, Report};

const ISSUES_URL: &str = "https://github.com/thelastfantasy/sub-adjust/issues";

// 默认的 `Assets` 只含组件自带的图标，这里额外嵌入界面用到的几个 Lucide 图标
gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Captions,
        TimerReset,
        ArrowRightLeft,
        Gauge,
        Files,
        RotateCcw,
        SquareTerminal
    ]
);

struct AppAssets;

impl gpui_kit::AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

pub fn run() {
    gpui_kit::application().with_assets(AppAssets).run(|cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(880.), px(640.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(720.), px(560.))),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: Some(format!("sub-adjust v{}", env!("CARGO_PKG_VERSION")).into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| MainView::new(window, cx))).detach_and_log_err(cx);
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Adjust,
    Convert,
    Fps,
}

impl Page {
    const ALL: [Page; 3] = [Page::Adjust, Page::Convert, Page::Fps];

    fn label(self) -> &'static str {
        match self {
            Page::Adjust => "时间轴调整",
            Page::Convert => "SRT 转 ASS",
            Page::Fps => "帧率转换",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Page::Adjust => IconName::TimerReset,
            Page::Convert => IconName::ArrowRightLeft,
            Page::Fps => IconName::Gauge,
        }
    }
}

struct MainView {
    page: Page,
    adjust: Entity<adjust::AdjustPage>,
    convert: Entity<convert::ConvertPage>,
    fps: Entity<fps::FpsPage>,
}

impl MainView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dir = workdir::initial_dir();
        Self {
            page: Page::Adjust,
            adjust: cx.new(|cx| adjust::AdjustPage::new(dir.clone(), window, cx)),
            convert: cx.new(|cx| convert::ConvertPage::new(dir, window, cx)),
            fps: cx.new(|cx| fps::FpsPage::new(window, cx)),
        }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items = Page::ALL.map(|page| {
            SidebarMenuItem::new(page.label())
                .icon(Icon::new(page.icon()))
                .active(self.page == page)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    cx.notify();
                }))
        });

        Sidebar::new("nav")
            .collapsible(false)
            .w(px(200.))
            .header(
                SidebarHeader::new().child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .size_8()
                                .flex_none()
                                .rounded_md()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(cx.theme().primary)
                                .text_color(cx.theme().primary_foreground)
                                .child(Icon::new(IconName::Captions)),
                        )
                        .child(
                            v_flex()
                                .child(div().text_sm().font_semibold().child("字幕工具箱"))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(concat!("sub-adjust v", env!("CARGO_PKG_VERSION"))),
                                ),
                        ),
                ),
            )
            .child(SidebarGroup::new("功能").child(SidebarMenu::new().children(items)))
            .footer(
                SidebarFooter::new().child(
                    v_flex()
                        .items_start()
                        .child(
                            Button::new("cli-help")
                                .ghost()
                                .small()
                                .icon(Icon::new(IconName::SquareTerminal))
                                .label("命令行帮助")
                                .on_click(|_, window, cx| show_cli_help(window, cx)),
                        )
                        .child(
                            Button::new("feedback")
                                .ghost()
                                .small()
                                .icon(Icon::new(IconName::Github))
                                .label("反馈问题")
                                .on_click(|_, _, cx| cx.open_url(ISSUES_URL)),
                        ),
                ),
            )
    }
}

impl Render for MainView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.page {
            Page::Adjust => self.adjust.clone().into_any_element(),
            Page::Convert => self.convert.clone().into_any_element(),
            Page::Fps => self.fps.clone().into_any_element(),
        };

        h_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.sidebar(cx))
            .child(div().flex_1().min_w_0().h_full().child(content))
    }
}

/// 页面骨架：标题与说明、可滚动的内容区、底部操作栏（左侧说明 + 右侧主按钮）。
fn page(
    title: &'static str,
    description: &'static str,
    body: impl IntoElement,
    summary: impl IntoElement,
    action: impl IntoElement,
    cx: &App,
) -> Div {
    v_flex()
        .size_full()
        .child(
            v_flex()
                .px_6()
                .pt_5()
                .pb_3()
                .gap_1()
                .child(div().text_xl().font_semibold().child(title))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(description),
                ),
        )
        .child(
            div()
                .id("page-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(v_flex().px_6().pb_4().gap_4().child(body)),
        )
        .child(
            h_flex()
                .px_6()
                .py_3()
                .gap_4()
                .justify_between()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(summary),
                )
                .child(action),
        )
}

/// 接受从系统拖入的文件 / 文件夹：拖到上方时高亮，松开后交给 `on_drop` 处理。
fn accept_drop<V: 'static>(
    el: Div,
    cx: &mut Context<V>,
    on_drop: impl Fn(&mut V, &[PathBuf], &mut Context<V>) + 'static,
) -> Div {
    el.drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().drop_target))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| on_drop(this, paths.paths(), cx)))
}

/// 拖入路径对应的工作目录：拖入文件夹即该文件夹，拖入文件则为其所在的文件夹。
fn dropped_dir(paths: &[PathBuf]) -> Option<PathBuf> {
    let first = paths.first()?;
    if first.is_dir() {
        Some(first.clone())
    } else {
        first.parent().map(Path::to_path_buf)
    }
}

/// 拖入路径中的字幕文件：文件按扩展名筛选，文件夹取其中的字幕（不含子目录）。
fn dropped_subtitles(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .flat_map(|p| {
            if p.is_dir() {
                scan(p, jobs::ALL_FORMATS)
            } else if Format::from_path(p).is_some() {
                vec![p.clone()]
            } else {
                Vec::new()
            }
        })
        .collect()
}

/// 带标题的分组。
fn section(title: &'static str) -> GroupBox {
    GroupBox::new()
        .fill()
        .title(div().text_sm().font_semibold().child(title))
}

/// 表单行：左侧固定宽度的标签，右侧控件。
fn field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    h_flex()
        .gap_3()
        .child(div().w(px(96.)).flex_none().text_sm().child(label))
        .child(div().flex_1().min_w_0().child(control))
}

/// 主操作按钮，执行中显示加载状态。
fn action_button(id: &'static str, label: &'static str, running: bool) -> Button {
    use gpui_kit::component::Disableable as _;
    Button::new(id)
        .primary()
        .icon(Icon::new(IconName::Play))
        .label(if running { "处理中…" } else { label })
        .loading(running)
        .disabled(running)
}

fn format_tag(path: &Path) -> Tag {
    match Format::from_path(path) {
        Some(Format::Srt) => Tag::info().child("SRT"),
        Some(Format::Ass) => Tag::success().child("ASS"),
        Some(Format::Ssa) => Tag::warning().child("SSA"),
        None => Tag::secondary().child("?"),
    }
}

/// 文件列表中的一行：文件，以及可选的说明（如失败原因）。
struct FileRow {
    path: PathBuf,
    detail: Option<SharedString>,
}

impl From<&PathBuf> for FileRow {
    fn from(path: &PathBuf) -> Self {
        Self {
            path: path.clone(),
            detail: None,
        }
    }
}

/// 文件列表：带边框的列表框，每行为格式标签 + 文件名（+ 说明），内容多时可滚动；为空时显示提示。
fn file_list(id: &'static str, files: &[PathBuf], empty: &'static str, cx: &App) -> AnyElement {
    file_rows(id, files.iter().map(FileRow::from).collect(), empty, 190., cx)
}

fn file_rows(id: &'static str, rows: Vec<FileRow>, empty: &'static str, max_h: f32, cx: &App) -> AnyElement {
    if rows.is_empty() {
        return h_flex()
            .py_4()
            .justify_center()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::new(IconName::Info).small())
            .child(empty)
            .into_any_element();
    }
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    div()
        .id(id)
        .max_h(px(max_h))
        .overflow_y_scroll()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(cx.theme().background)
        .child(v_flex().children(rows.into_iter().enumerate().map(move |(i, row)| {
            v_flex()
                .px_3()
                .py_1p5()
                .gap_0p5()
                .when(i > 0, |d| d.border_t_1().border_color(border))
                .child(
                    h_flex().gap_2().child(format_tag(&row.path).xsmall()).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .child(SharedString::from(jobs::display_name(&row.path))),
                    ),
                )
                .when_some(row.detail, |d, detail| {
                    d.child(div().text_xs().text_color(muted).whitespace_normal().child(detail))
                })
        })))
        .into_any_element()
}

/// 目录分组：路径 + 更改/刷新按钮 + 文件列表。
fn dir_section(
    id: &'static str,
    dir: &Path,
    files: &[PathBuf],
    empty: &'static str,
    on_change: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_refresh: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    section("工作目录").child(
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(Icon::new(IconName::FolderOpen).text_color(cx.theme().muted_foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .child(SharedString::from(dir.display().to_string())),
                    )
                    .child(
                        Button::new((id, 0usize))
                            .small()
                            .outline()
                            .label("更改")
                            .on_click(on_change),
                    )
                    .child(
                        Button::new((id, 1usize))
                            .small()
                            .ghost()
                            .icon(Icon::new(IconName::RefreshCw))
                            .tooltip("重新扫描")
                            .on_click(on_refresh),
                    ),
            )
            .child(file_list(id, files, empty, cx)),
    )
}

/// 弹出目录选择框，选中后回调。
fn pick_dir<V: 'static>(cx: &mut Context<V>, on_pick: impl FnOnce(&mut V, PathBuf, &mut Context<V>) + 'static) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("选择字幕所在目录".into()),
    });
    cx.spawn(async move |this, cx| {
        if let Ok(Ok(Some(mut paths))) = rx.await
            && let Some(dir) = paths.pop()
        {
            workdir::save_last_dir(&dir);
            let _ = this.update(cx, |this, cx| on_pick(this, dir, cx));
        }
    })
    .detach();
}

/// 处理完成后展示结果。
///
/// `list_outputs` 为真（生成了新文件的操作）时总是弹窗列出输出文件，并提供"在文件夹中显示"；
/// 否则全部成功时只弹出通知，有失败或注意事项时才弹窗。
fn show_report(report: &Report, list_outputs: bool, window: &mut Window, cx: &mut App) {
    let outputs: Vec<PathBuf> = if list_outputs {
        report.outputs().cloned().collect()
    } else {
        Vec::new()
    };
    if outputs.is_empty() && !report.has_details() {
        window.push_notification(Notification::success(report.headline()).title("处理完成"), cx);
        return;
    }

    let title = if report.failed.is_empty() {
        "处理完成"
    } else {
        "部分文件处理失败"
    };
    let headline: SharedString = report.headline().into();
    let failed: Vec<(PathBuf, SharedString)> = report
        .failed
        .iter()
        .map(|(p, reason)| (p.clone(), reason.clone().into()))
        .collect();
    let notes = report.notes.clone();

    window.open_dialog(cx, move |dialog, _, cx| {
        let heading = |text: &'static str| div().text_sm().font_semibold().child(text);
        let mut body = v_flex().gap_3().child(div().text_sm().child(headline.clone()));
        if !outputs.is_empty() {
            body = body
                .child(heading("输出文件"))
                .child(file_list("report-outputs", &outputs, "", cx));
        }
        if !failed.is_empty() {
            let rows = failed
                .iter()
                .map(|(path, reason)| FileRow {
                    path: path.clone(),
                    detail: Some(reason.clone()),
                })
                .collect();
            body = body
                .child(heading("失败"))
                .child(file_rows("report-failed", rows, "", 180., cx));
        }
        for (i, note) in notes.iter().enumerate() {
            body = body
                .child(heading("注意"))
                .child(
                    div()
                        .text_sm()
                        .child(TextView::markdown(("report-note", i), note.message.clone())),
                )
                .child(file_rows(
                    "report-note-files",
                    note.files.iter().map(FileRow::from).collect(),
                    "",
                    120.,
                    cx,
                ));
        }

        let reveal = outputs.first().cloned().map(|first| {
            Button::new("reveal")
                .outline()
                .icon(Icon::new(IconName::FolderOpen))
                .label("在文件夹中显示")
                .on_click(move |_, _, cx| cx.reveal_path(&first))
        });
        dialog
            .title(title)
            .w(px(560.))
            .child(div().id("report").max_h(px(440.)).overflow_y_scroll().child(body))
            .footer(
                DialogFooter::new()
                    .gap_2()
                    .children(reveal)
                    .child(DialogClose::new().child(Button::new("close-report").primary().label("关闭"))),
            )
    });
}

/// 弹窗显示命令行帮助（与终端中 `--help` 的内容一致）。
fn show_cli_help(window: &mut Window, cx: &mut App) {
    let help: SharedString = crate::cli::help_text().into();
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog.title("命令行帮助").w(px(640.)).child(
            div()
                .id("cli-help")
                .max_h(px(420.))
                .overflow_y_scroll()
                .p_3()
                .rounded_md()
                .bg(cx.theme().muted)
                .font_family(cx.theme().mono_font_family.clone())
                .text_xs()
                .whitespace_normal()
                .child(help.clone()),
        )
    });
}

fn notify_error(message: &str, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(message.to_owned()), cx);
}

/// 在后台线程执行 `job`，完成后回到 UI 线程调用 `done`。
fn run_in_background<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    list_outputs: bool,
    job: impl FnOnce() -> Report + Send + 'static,
    done: impl FnOnce(&mut V, &mut Window, &mut Context<V>) + 'static,
) {
    let task = cx.background_executor().spawn(async move { job() });
    cx.spawn_in(window, async move |this, cx| {
        let report = task.await;
        let _ = this.update_in(cx, |this, window, cx| {
            show_report(&report, list_outputs, window, cx);
            done(this, window, cx);
            cx.notify();
        });
    })
    .detach();
}

fn scan(dir: &Path, formats: &[Format]) -> Vec<PathBuf> {
    jobs::scan_dir(dir, formats).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_paths() {
        let dir = std::env::temp_dir().join(format!("sub-adjust-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["a.ass", "b.srt", "notes.txt", "sub/c.ssa"] {
            std::fs::write(dir.join(name), "").unwrap();
        }

        assert_eq!(dropped_dir(std::slice::from_ref(&dir)), Some(dir.clone()));
        assert_eq!(dropped_dir(&[dir.join("a.ass")]), Some(dir.clone()));
        assert_eq!(dropped_dir(&[]), None);

        // 文件夹只取当前层的字幕；单独拖入的文件按扩展名筛选
        let got = dropped_subtitles(&[dir.clone(), dir.join("notes.txt"), dir.join("sub/c.ssa")]);
        assert_eq!(got, [dir.join("a.ass"), dir.join("b.srt"), dir.join("sub/c.ssa")]);

        std::fs::remove_dir_all(dir).unwrap();
    }
}
