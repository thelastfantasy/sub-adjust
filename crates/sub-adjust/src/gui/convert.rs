use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Window, div, px};
use subtitle_core::Format;
use subtitle_core::convert::DEFAULT_TEMPLATE;

use super::{action_button, dir_section, notify_error, page, section};
use crate::jobs;

pub struct ConvertPage {
    dir: PathBuf,
    files: Vec<PathBuf>,
    template: Entity<TextareaState>,
    running: bool,
}

impl ConvertPage {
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
            return notify_error("当前目录中没有找到 SRT 文件", window, cx);
        }
        let template = self.template.read(cx).value().to_string();
        let files = self.files.clone();
        self.running = true;
        cx.notify();
        super::run_in_background(
            window,
            cx,
            true,
            move || jobs::convert(&files, &template),
            |this, _, _| this.running = false,
        );
    }
}

impl Render for ConvertPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let template_section = section("ASS 模板").child(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .justify_between()
                        .child(div().flex_1().min_w_0().text_xs().child(
                            "{filename} 会替换为文件名。对白样式：只有一个样式时用它，否则优先用名称含 default 的样式。",
                        ))
                        .child(
                            Button::new("reset-template")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::RotateCcw))
                                .label("恢复默认")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.template
                                        .update(cx, |state, cx| state.set_value(DEFAULT_TEMPLATE, window, cx));
                                })),
                        ),
                )
                .child(div().h(px(220.)).child(Textarea::new(&self.template).h_full())),
        );

        let body = v_flex()
            .gap_4()
            .child(dir_section(
                "convert-dir",
                &self.dir,
                &self.files,
                "该目录下没有 SRT 文件",
                cx.listener(|_, _, _, cx| {
                    super::pick_dir(cx, |this: &mut Self, dir, cx| {
                        this.dir = dir;
                        this.refresh(cx);
                    })
                }),
                cx.listener(|this, _, _, cx| this.refresh(cx)),
                cx,
            ))
            .child(template_section);

        let summary = if self.files.is_empty() {
            "当前目录中没有 SRT 文件".to_owned()
        } else {
            format!("将 {} 个 SRT 转换为「文件名.converted.ass」", self.files.len())
        };

        super::accept_drop(
            page(
                "SRT 转 ASS",
                "将目录中的 SRT 字幕转换为 ASS，斜体、粗体、颜色、定位等标签会一并转换。也可以把文件夹拖进窗口。",
                body,
                summary,
                action_button("run-convert", "开始转换", self.running)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                cx,
            ),
            cx,
            |this: &mut Self, paths, cx| {
                if let Some(dir) = super::dropped_dir(paths) {
                    super::workdir::save_last_dir(&dir);
                    this.dir = dir;
                    this.refresh(cx);
                }
            },
        )
    }
}
