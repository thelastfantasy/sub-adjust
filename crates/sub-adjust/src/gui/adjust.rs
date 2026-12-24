use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Window, div, px};
use subtitle_core::Shift;
use subtitle_core::filter::Layers;

use crate::jobs;

pub struct AdjustTab {
    dir: PathBuf,
    files: Vec<PathBuf>,
    offset: Entity<InputState>,
    /// 0 = 延后，1 = 提前
    direction: usize,
    layers: Entity<InputState>,
    styles: Entity<InputState>,
    skip_comments: bool,
    running: bool,
}

impl AdjustTab {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            files: super::scan(&dir, jobs::ALL_FORMATS),
            dir,
            offset: cx.new(|cx| InputState::new(window, cx).default_value("10.5")),
            direction: 0,
            layers: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("all 或 0,1,2")
                    .default_value("all")
            }),
            styles: cx.new(|cx| InputState::new(window, cx).placeholder("留空表示全部样式，多个用逗号分隔")),
            skip_comments: false,
            running: false,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.files = super::scan(&self.dir, jobs::ALL_FORMATS);
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let error = |msg: &str, window: &mut Window, cx: &mut Context<Self>| {
            window.push_notification(Notification::error(msg.to_owned()), cx);
        };

        let offset = match self.offset.read(cx).value().trim().parse::<f64>() {
            Ok(v) if v.is_finite() => v,
            _ => return error("时间偏移量必须是数字（整数或小数）", window, cx),
        };
        let Ok(layers) = Layers::parse(&self.layers.read(cx).value()) else {
            return error("图层号必须是逗号分隔的整数，或 all", window, cx);
        };
        if self.files.is_empty() {
            return error("当前目录中没有找到字幕文件", window, cx);
        }

        let styles = self
            .styles
            .read(cx)
            .value()
            .split([',', '，'])
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        let filter = jobs::selection(layers, styles, self.skip_comments);
        let shift = Shift::from_secs(if self.direction == 1 { -offset } else { offset });
        let files = self.files.clone();

        self.running = true;
        cx.notify();
        super::run_in_background(
            window,
            cx,
            move || jobs::adjust(&files, shift, &*filter),
            |this, _, _| this.running = false,
        );
    }
}

fn field(label: &'static str, input: impl IntoElement) -> impl IntoElement {
    h_flex()
        .gap_3()
        .child(div().w(px(130.)).flex_none().text_sm().child(label))
        .child(div().flex_1().child(input))
}

impl Render for AdjustTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_4()
            .child(
                div().text_sm().text_color(cx.theme().muted_foreground).child(
                    "批量调整目录中所有 ASS、SSA、SRT 字幕的时间轴（不含子目录）。处理后会覆盖原文件，建议先备份。",
                ),
            )
            .child(super::dir_row(
                "adjust-dir",
                &self.dir,
                self.files.len(),
                "字幕",
                cx.listener(|_, _, _, cx| {
                    super::pick_dir(cx, |this: &mut Self, dir, cx| {
                        this.dir = dir;
                        this.refresh(cx);
                    })
                }),
                cx.listener(|this, _, _, cx| this.refresh(cx)),
                cx,
            ))
            .child(field("时间偏移量（秒）", Input::new(&self.offset)))
            .child(field(
                "调整方向",
                RadioGroup::horizontal("direction")
                    .child(Radio::new("delay").label("延后"))
                    .child(Radio::new("advance").label("提前"))
                    .selected_index(Some(self.direction))
                    .on_change(cx.listener(|this, ix: &usize, _, cx| {
                        this.direction = *ix;
                        cx.notify();
                    })),
            ))
            .child(field("图层（ASS/SSA）", Input::new(&self.layers)))
            .child(field("样式（ASS/SSA）", Input::new(&self.styles)))
            .child(field(
                "",
                Checkbox::new("skip-comments")
                    .label("不调整注释行（Comment）")
                    .checked(self.skip_comments)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.skip_comments = *checked;
                        cx.notify();
                    })),
            ))
            .child(
                h_flex().justify_center().pt_2().child(
                    Button::new("run-adjust")
                        .primary()
                        .w(px(160.))
                        .label(SharedString::from(if self.running {
                            "处理中…"
                        } else {
                            "开始处理"
                        }))
                        .loading(self.running)
                        .disabled(self.running)
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
            )
    }
}
