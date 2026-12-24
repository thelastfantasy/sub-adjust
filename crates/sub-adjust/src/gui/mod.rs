//! 图形界面：一个窗口，三个功能页。

mod adjust;
mod convert;
mod fps;

use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Context, Entity, PathPromptOptions, SharedString, Window, WindowBounds, WindowOptions, div, px, size,
};

use crate::jobs::{self, Report};

const ISSUES_URL: &str = "https://github.com/thelastfantasy/sub-adjust/issues";

pub fn run() {
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(640.), px(600.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: Some(format!("sub-adjust v{}", env!("CARGO_PKG_VERSION")).into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| MainView::new(window, cx))).detach_and_log_err(cx);
    });
}

struct MainView {
    active_tab: usize,
    adjust: Entity<adjust::AdjustTab>,
    convert: Entity<convert::ConvertTab>,
    fps: Entity<fps::FpsTab>,
}

impl MainView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dir = initial_dir();
        Self {
            active_tab: 0,
            adjust: cx.new(|cx| adjust::AdjustTab::new(dir.clone(), window, cx)),
            convert: cx.new(|cx| convert::ConvertTab::new(dir, window, cx)),
            fps: cx.new(|cx| fps::FpsTab::new(window, cx)),
        }
    }
}

impl Render for MainView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.active_tab {
            0 => self.adjust.clone().into_any_element(),
            1 => self.convert.clone().into_any_element(),
            _ => self.fps.clone().into_any_element(),
        };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                TabBar::new("tabs")
                    .px_3()
                    .pt_2()
                    .selected_index(self.active_tab)
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.active_tab = *ix;
                        cx.notify();
                    }))
                    .child(Tab::new().label("时间轴调整"))
                    .child(Tab::new().label("SRT 转 ASS"))
                    .child(Tab::new().label("帧率转换")),
            )
            .child(div().flex_1().min_h_0().p_4().child(content))
            .child(
                h_flex()
                    .px_4()
                    .py_2()
                    .justify_between()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .child(
                        Button::new("feedback")
                            .link()
                            .xsmall()
                            .label("反馈问题")
                            .on_click(|_, _, cx| cx.open_url(ISSUES_URL)),
                    ),
            )
    }
}

/// 默认工作目录：当前目录；若为根目录（如 macOS 从 Finder 启动），改用程序所在目录，
/// 位于 `.app` 包内时取 `.app` 所在的目录。
fn initial_dir() -> PathBuf {
    if let Ok(dir) = std::env::current_dir()
        && dir.parent().is_some()
    {
        return dir;
    }
    let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    else {
        return PathBuf::from(".");
    };
    exe_dir
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .and_then(Path::parent)
        .map_or(exe_dir.clone(), Path::to_path_buf)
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
            let _ = this.update(cx, |this, cx| on_pick(this, dir, cx));
        }
    })
    .detach();
}

/// 目录行：显示路径与找到的文件数，附带"更改目录"和"刷新"按钮。
fn dir_row(
    id: &'static str,
    dir: &Path,
    file_count: usize,
    kind: &str,
    on_change: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    on_refresh: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(dir.display().to_string())),
                )
                .child(
                    Button::new((id, 0usize))
                        .small()
                        .outline()
                        .label("更改目录")
                        .on_click(on_change),
                )
                .child(
                    Button::new((id, 1usize))
                        .small()
                        .ghost()
                        .label("刷新")
                        .on_click(on_refresh),
                ),
        )
        .child(
            div()
                .text_sm()
                .text_color(if file_count == 0 {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                })
                .child(if file_count == 0 {
                    format!("该目录下没有{kind}文件")
                } else {
                    format!("找到 {file_count} 个{kind}文件")
                }),
        )
}

/// 处理完成后展示结果：全部成功用通知，有失败或注意事项时弹窗。
fn show_report(report: &Report, window: &mut Window, cx: &mut App) {
    let summary = report.summary();
    if !report.has_details() {
        window.push_notification(Notification::success(summary).title("处理完成"), cx);
        return;
    }
    let title = if report.failed.is_empty() {
        "处理完成"
    } else {
        "部分文件处理失败"
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog.title(title).w(px(520.)).child(
            div()
                .id("report")
                .max_h(px(360.))
                .overflow_y_scroll()
                .text_sm()
                .whitespace_normal()
                .text_color(cx.theme().foreground)
                .child(summary.clone()),
        )
    });
}

/// 在后台线程执行 `job`，完成后回到 UI 线程调用 `done`。
fn run_in_background<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    job: impl FnOnce() -> Report + Send + 'static,
    done: impl FnOnce(&mut V, &mut Window, &mut Context<V>) + 'static,
) {
    let task = cx.background_executor().spawn(async move { job() });
    cx.spawn_in(window, async move |this, cx| {
        let report = task.await;
        let _ = this.update_in(cx, |this, window, cx| {
            show_report(&report, window, cx);
            done(this, window, cx);
            cx.notify();
        });
    })
    .detach();
}

fn scan(dir: &Path, formats: &[subtitle_core::Format]) -> Vec<PathBuf> {
    jobs::scan_dir(dir, formats).unwrap_or_default()
}
