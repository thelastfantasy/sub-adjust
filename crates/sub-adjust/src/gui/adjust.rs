use std::path::PathBuf;

use super::controls::{Checkbox, Radio, RadioGroup};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Window, div};
use subtitle_core::Shift;
use subtitle_core::filter::Layers;

use super::selection::FileSelection;
use super::state::AdjustState;
use super::{action_button, dir_section, field, notify_error, page, section};
use crate::jobs;

pub struct AdjustPage {
    dir: PathBuf,
    files: FileSelection,
    offset: Entity<InputState>,
    advance: bool,
    layers: Entity<InputState>,
    styles: Entity<InputState>,
    skip_comments: bool,
    running: bool,
}

impl AdjustPage {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let offset = cx.new(|cx| InputState::new(window, cx).default_value("10.5"));
        // 偏移量变化时刷新底部的操作说明
        cx.observe(&offset, |_, _, cx| cx.notify()).detach();
        let mut files = FileSelection::tree(dir.clone());
        files.set_files(super::scan(&dir, jobs::ALL_FORMATS));
        Self {
            files,
            dir,
            offset,
            advance: false,
            layers: cx.new(|cx| InputState::new(window, cx).placeholder("全部图层；或 0,1,2")),
            styles: cx.new(|cx| InputState::new(window, cx).placeholder("全部样式；或 Default,Sign")),
            skip_comments: false,
            running: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn snapshot(&self, cx: &App) -> AdjustState {
        AdjustState {
            dir: self.dir.clone(),
            selection: self.files.state(),
            offset: self.offset.read(cx).value().to_string(),
            advance: self.advance,
            layers: self.layers.read(cx).value().to_string(),
            styles: self.styles.read(cx).value().to_string(),
            skip_comments: self.skip_comments,
        }
    }

    /// 恢复自动更新重启前的状态（目录已在创建时设置）。
    pub fn restore(&mut self, state: &AdjustState, window: &mut Window, cx: &mut Context<Self>) {
        self.files.restore(&state.selection);
        self.advance = state.advance;
        self.skip_comments = state.skip_comments;
        super::set_input(&self.offset, &state.offset, window, cx);
        super::set_input(&self.layers, &state.layers, window, cx);
        super::set_input(&self.styles, &state.styles, window, cx);
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.files.set_files(super::scan(&self.dir, jobs::ALL_FORMATS));
        cx.notify();
    }

    fn set_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.files.set_root(dir.clone());
        self.dir = dir;
        self.refresh(cx);
    }

    fn offset_secs(&self, cx: &Context<Self>) -> Option<f64> {
        self.offset
            .read(cx)
            .value()
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
    }

    fn summary(&self, cx: &Context<Self>) -> String {
        let selected = self.files.selected_count();
        match self.offset_secs(cx) {
            _ if self.files.is_empty() => "当前目录中没有字幕文件".into(),
            _ if selected == 0 => "请至少勾选一个文件".into(),
            Some(secs) => format!(
                "将 {selected} 个文件{} {} 秒，并覆盖原文件{}",
                if self.advance { "提前" } else { "延后" },
                secs.abs(),
                super::excluded_note(self.files.len() - selected)
            ),
            None => "请输入有效的时间偏移量".into(),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if super::restarting(window, cx) {
            return;
        }
        let Some(offset) = self.offset_secs(cx) else {
            return notify_error("时间偏移量必须是数字（整数或小数）", window, cx);
        };
        let Ok(layers) = Layers::parse(&self.layers.read(cx).value()) else {
            return notify_error("图层号必须是逗号分隔的整数，或留空表示全部", window, cx);
        };
        if self.files.is_empty() {
            return notify_error("当前目录中没有找到字幕文件", window, cx);
        }
        let files = self.files.selected();
        if files.is_empty() {
            return notify_error("请至少勾选一个文件", window, cx);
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
        let shift = Shift::from_secs(if self.advance { -offset } else { offset });

        self.running = true;
        cx.notify();
        super::run_in_background(
            window,
            cx,
            false,
            Some(self.dir.clone()),
            move || jobs::adjust(&files, shift, &*filter),
            |this, _, cx| {
                this.running = false;
                this.refresh(cx);
            },
        );
    }
}

impl Render for AdjustPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = super::selection_list(
            "adjust-files",
            &self.files,
            "该目录及子目录中没有 ASS / SSA / SRT 文件",
            cx,
            |this: &mut Self| &mut this.files,
        );
        let body = v_flex()
            .gap_4()
            .child(dir_section(
                "adjust-dir",
                &self.dir,
                list,
                cx.listener(|_, _, _, cx| super::pick_dir(cx, |this: &mut Self, dir, cx| this.set_dir(dir, cx))),
                cx.listener(|this, _, _, cx| this.refresh(cx)),
                cx,
            ))
            .child(
                section("偏移").child(
                    v_flex()
                        .gap_3()
                        .child(field(
                            "偏移量",
                            Input::new(&self.offset).suffix(div().text_sm().child("秒")),
                        ))
                        .child(field(
                            "方向",
                            RadioGroup::horizontal("direction")
                                .child(Radio::new("delay").label("延后"))
                                .child(Radio::new("advance").label("提前"))
                                .selected_index(Some(self.advance as usize))
                                .on_change(cx.listener(|this, ix: &usize, _, cx| {
                                    this.advance = *ix == 1;
                                    cx.notify();
                                })),
                        )),
                ),
            )
            .child(
                section("范围（仅 ASS / SSA）").child(
                    v_flex()
                        .gap_3()
                        .child(field("图层", Input::new(&self.layers)))
                        .child(field("样式", Input::new(&self.styles)))
                        .child(field(
                            "",
                            Checkbox::new("skip-comments")
                                .label("不调整注释行（Comment）")
                                .checked(self.skip_comments)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.skip_comments = *checked;
                                    cx.notify();
                                })),
                        )),
                ),
            );

        let summary = div()
            .when(self.files.selected_count() > 0, |d| d.text_color(cx.theme().foreground))
            .child(self.summary(cx));

        super::accept_drop(
            page(
                "时间轴调整",
                "批量平移勾选的字幕的时间轴，子目录中的文件需勾选后才会处理；也可以把文件夹拖进窗口。处理后会覆盖原文件，建议先备份。",
                body,
                summary,
                action_button("run-adjust", "开始处理", self.running)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                cx,
            ),
            cx,
            |this: &mut Self, paths, cx| {
                if let Some(dir) = super::dropped_dir(paths) {
                    super::workdir::save_last_dir(&dir);
                    this.set_dir(dir, cx);
                }
            },
        )
    }
}
