use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, PathPromptOptions, Window, div, px};

use super::selection::FileSelection;
use super::state::FpsState;
use super::{action_button, notify_error, page, section};
use crate::jobs;

const COMMON_FRAMERATES: &[&str] = &["23.976", "24", "25", "29.97", "30", "59.94", "60"];

pub struct FpsPage {
    files: FileSelection,
    source: Entity<InputState>,
    target: Entity<InputState>,
    running: bool,
}

impl FpsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let source = cx.new(|cx| InputState::new(window, cx).default_value("23.976"));
        let target = cx.new(|cx| InputState::new(window, cx).placeholder("例如 25"));
        for input in [&source, &target] {
            cx.observe(input, |_, _, cx| cx.notify()).detach();
        }
        Self {
            files: FileSelection::flat(),
            source,
            target,
            running: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn snapshot(&self, cx: &App) -> FpsState {
        FpsState {
            selection: self.files.state(),
            source: self.source.read(cx).value().to_string(),
            target: self.target.read(cx).value().to_string(),
        }
    }

    /// 恢复自动更新重启前的状态。
    pub fn restore(&mut self, state: &FpsState, window: &mut Window, cx: &mut Context<Self>) {
        self.files.restore(&state.selection);
        super::set_input(&self.source, &state.source, window, cx);
        super::set_input(&self.target, &state.target, window, cx);
        cx.notify();
    }

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("选择需要转换的字幕文件".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    // 追加到列表（去重），可多次选择
                    this.files.add(
                        paths
                            .into_iter()
                            .filter(|p| subtitle_core::Format::from_path(p).is_some()),
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn rates(&self, cx: &Context<Self>) -> (Option<f64>, Option<f64>) {
        let parse = |input: &Entity<InputState>| {
            input
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        (parse(&self.source), parse(&self.target))
    }

    fn summary(&self, cx: &Context<Self>) -> String {
        let selected = self.files.selected_count();
        match self.rates(cx) {
            _ if self.files.is_empty() => "请先选择字幕文件".into(),
            _ if selected == 0 => "请至少勾选一个文件".into(),
            (Some(s), Some(t)) => format!(
                "{selected} 个文件：{s} → {t} fps，时间轴 ×{:.4}，另存为新文件{}",
                s / t,
                super::excluded_note(self.files.len() - selected)
            ),
            _ => "请填写源帧率和目标帧率".into(),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if super::restarting(window, cx) {
            return;
        }
        let (Some(source), Some(target)) = self.rates(cx) else {
            return notify_error("源帧率和目标帧率必须是大于 0 的数字", window, cx);
        };
        if self.files.is_empty() {
            return notify_error("请先选择需要转换的字幕文件", window, cx);
        }
        let files = self.files.selected();
        if files.is_empty() {
            return notify_error("请至少勾选一个文件", window, cx);
        }
        self.running = true;
        cx.notify();
        super::run_in_background(
            window,
            cx,
            true,
            None,
            move || jobs::rescale(&files, source, target),
            |this, _, _| this.running = false,
        );
    }

    fn rate_column(
        &self,
        label: &'static str,
        id: &'static str,
        input: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(div().text_sm().child(label))
            .child(Input::new(input).suffix(div().text_sm().child("fps")))
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .children(COMMON_FRAMERATES.iter().enumerate().map(|(ix, rate)| {
                        let input = input.clone();
                        Button::new((id, ix))
                            .xsmall()
                            .outline()
                            .label(*rate)
                            .on_click(cx.listener(move |_, _, window, cx| {
                                input.update(cx, |state, cx| state.set_value(*rate, window, cx));
                            }))
                    })),
            )
    }
}

impl Render for FpsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = super::selection_list(
            "fps-files",
            &self.files,
            "支持 ASS / SSA / SRT，可多选，也可以把文件或文件夹拖进窗口",
            cx,
            |this: &mut Self| &mut this.files,
        );
        let files_section =
            section("字幕文件").child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("pick-files")
                                    .outline()
                                    .small()
                                    .icon(Icon::new(IconName::Files))
                                    .label("选择文件")
                                    .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                            )
                            .when(!self.files.is_empty(), |row| {
                                row.child(Button::new("clear-files").ghost().small().label("清空").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.files.clear();
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("可多次选择，文件会追加到列表"),
                            ),
                    )
                    .child(list),
            );

        let source = self.source.clone();
        let target = self.target.clone();
        let rates_section = section("帧率").child(
            h_flex()
                .gap_4()
                .items_start()
                .child(self.rate_column("源字幕对应的视频", "src-rate", &source, cx))
                .child(
                    div()
                        .pt(px(30.))
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(IconName::ArrowRight)),
                )
                .child(self.rate_column("目标视频", "dst-rate", &target, cx)),
        );

        super::accept_drop(
            page(
                "帧率转换",
                "按视频帧率的变化换算字幕时间轴。原文件保留，结果另存为「原文件名.目标帧率-converted.扩展名」。",
                v_flex().gap_4().child(files_section).child(rates_section),
                self.summary(cx),
                action_button("run-fps", "开始转换", self.running)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                cx,
            ),
            cx,
            |this: &mut Self, paths, cx| {
                // 追加到列表（去重）
                this.files.add(super::dropped_subtitles(paths));
                cx.notify();
            },
        )
    }
}
