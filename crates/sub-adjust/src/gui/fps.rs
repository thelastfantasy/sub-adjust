use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, PathPromptOptions, SharedString, Window, div, px};

use crate::jobs;

const COMMON_FRAMERATES: &[&str] = &["23.976", "24", "25", "29.97", "30", "50", "59.94", "60", "120"];

pub struct FpsTab {
    files: Vec<PathBuf>,
    source: Entity<InputState>,
    target: Entity<InputState>,
    running: bool,
}

impl FpsTab {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            files: Vec::new(),
            source: cx.new(|cx| InputState::new(window, cx).default_value("23.976")),
            target: cx.new(|cx| InputState::new(window, cx).placeholder("例如 25")),
            running: false,
        }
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
                    this.files = paths
                        .into_iter()
                        .filter(|p| subtitle_core::Format::from_path(p).is_some())
                        .collect();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parse = |input: &Entity<InputState>, cx: &Context<Self>| {
            input
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        let (Some(source), Some(target)) = (parse(&self.source, cx), parse(&self.target, cx)) else {
            window.push_notification(Notification::error("源帧率和目标帧率必须是大于 0 的数字"), cx);
            return;
        };
        if self.files.is_empty() {
            window.push_notification(Notification::error("请先选择需要转换的字幕文件"), cx);
            return;
        }

        let files = self.files.clone();
        self.running = true;
        cx.notify();
        super::run_in_background(
            window,
            cx,
            move || jobs::rescale(&files, source, target),
            |this, _, _| this.running = false,
        );
    }

    fn rate_field(
        &self,
        label: &'static str,
        id: &'static str,
        input: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().w(px(80.)).flex_none().text_sm().child(label))
                    .child(div().w(px(160.)).child(Input::new(input))),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .pl(px(92.))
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

impl Render for FpsTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let file_list = if self.files.is_empty() {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("尚未选择文件")
        } else {
            div().text_sm().children(
                self.files
                    .iter()
                    .map(|p| div().truncate().child(SharedString::from(p.display().to_string()))),
            )
        };

        v_flex()
            .gap_4()
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(
                "按视频帧率变化换算字幕时间轴，支持 ASS、SSA、SRT。\
                 填写源字幕对应的视频帧率和目标视频帧率；原文件保留，结果另存为「原文件名.目标帧率-converted.扩展名」。",
            ))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        Button::new("pick-files")
                            .outline()
                            .small()
                            .label("选择文件")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                    )
                    .child(div().text_sm().text_color(cx.theme().muted_foreground).child(format!("已选择 {} 个文件", self.files.len()))),
            )
            .child(
                div()
                    .id("fps-files")
                    .max_h(px(120.))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(file_list),
            )
            .child(self.rate_field("源帧率", "src-rate", &self.source.clone(), cx))
            .child(self.rate_field("目标帧率", "dst-rate", &self.target.clone(), cx))
            .child(
                h_flex().justify_center().pt_2().child(
                    Button::new("run-fps")
                        .primary()
                        .w(px(160.))
                        .label(SharedString::from(if self.running { "转换中…" } else { "开始转换" }))
                        .loading(self.running)
                        .disabled(self.running)
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
            )
    }
}
