use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Window, div, px};
use subtitle_core::Format;
use subtitle_core::convert::DEFAULT_TEMPLATE;

use crate::jobs;

pub struct ConvertTab {
    dir: PathBuf,
    files: Vec<PathBuf>,
    template: Entity<TextareaState>,
    running: bool,
}

impl ConvertTab {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            files: super::scan(&dir, &[Format::Srt]),
            dir,
            template: cx.new(|cx| TextareaState::new(window, cx).default_value(DEFAULT_TEMPLATE)),
            running: false,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.files = super::scan(&self.dir, &[Format::Srt]);
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.is_empty() {
            window.push_notification(Notification::error("当前目录中没有找到 SRT 文件"), cx);
            return;
        }
        let template = self.template.read(cx).value().to_string();
        let files = self.files.clone();
        self.running = true;
        cx.notify();
        super::run_in_background(
            window,
            cx,
            move || jobs::convert(&files, &template),
            |this, _, _| this.running = false,
        );
    }
}

impl Render for ConvertTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .gap_4()
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(
                "将目录中的 SRT 字幕转换为 ASS，输出为「文件名.converted.ass」。\
                     模板中的 {filename} 会替换为文件名；对白使用的样式：只有一个样式时用它，\
                     否则优先用名称含 default 的样式，都没有则用第一个。",
            ))
            .child(super::dir_row(
                "convert-dir",
                &self.dir,
                self.files.len(),
                " SRT ",
                cx.listener(|_, _, _, cx| {
                    super::pick_dir(cx, |this: &mut Self, dir, cx| {
                        this.dir = dir;
                        this.refresh(cx);
                    })
                }),
                cx.listener(|this, _, _, cx| this.refresh(cx)),
                cx,
            ))
            .child(
                h_flex()
                    .justify_between()
                    .child(div().text_sm().child("ASS 元数据模板"))
                    .child(
                        Button::new("reset-template")
                            .ghost()
                            .xsmall()
                            .label("恢复默认")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.template
                                    .update(cx, |state, cx| state.set_value(DEFAULT_TEMPLATE, window, cx));
                            })),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(160.))
                    .child(Textarea::new(&self.template).h_full()),
            )
            .child(
                h_flex().justify_center().child(
                    Button::new("run-convert")
                        .primary()
                        .w(px(160.))
                        .label(SharedString::from(if self.running {
                            "转换中…"
                        } else {
                            "开始转换"
                        }))
                        .loading(self.running)
                        .disabled(self.running)
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
            )
    }
}
