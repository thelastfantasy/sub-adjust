use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Window, div, px};
use subtitle_core::Format;
use subtitle_core::convert::DEFAULT_TEMPLATE;

use super::selection::FileSelection;
use super::state::ConvertState;
use super::{action_button, dir_section, notify_error, page, section};
use crate::jobs;

pub struct ConvertPage {
    dir: PathBuf,
    files: FileSelection,
    template: Entity<TextareaState>,
    running: bool,
}

impl ConvertPage {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut files = FileSelection::tree(dir.clone());
        files.set_files(super::scan(&dir, &[Format::Srt]));
        Self {
            files,
            dir,
            template: cx.new(|cx| TextareaState::new(window, cx).default_value(DEFAULT_TEMPLATE)),
            running: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn snapshot(&self, cx: &App) -> ConvertState {
        ConvertState {
            dir: self.dir.clone(),
            selection: self.files.state(),
            template: self.template.read(cx).value().to_string(),
        }
    }

    /// 恢复自动更新重启前的状态（目录已在创建时设置）。
    pub fn restore(&mut self, state: &ConvertState, window: &mut Window, cx: &mut Context<Self>) {
        self.files.restore(&state.selection);
        let template = state.template.clone();
        self.template
            .update(cx, |input, cx| input.set_value(template, window, cx));
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.files.set_files(super::scan(&self.dir, &[Format::Srt]));
        cx.notify();
    }

    fn set_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.files.set_root(dir.clone());
        self.dir = dir;
        self.refresh(cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if super::restarting(window, cx) {
            return;
        }
        if self.files.is_empty() {
            return notify_error("当前目录中没有找到 SRT 文件", window, cx);
        }
        let files = self.files.selected();
        if files.is_empty() {
            return notify_error("请至少勾选一个文件", window, cx);
        }
        let template = self.template.read(cx).value().to_string();
        self.running = true;
        cx.notify();
        super::run_in_background(
            window,
            cx,
            true,
            Some(self.dir.clone()),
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

        let list = super::selection_list(
            "convert-files",
            &self.files,
            "该目录及子目录中没有 SRT 文件",
            cx,
            |this: &mut Self| &mut this.files,
        );
        let body = v_flex()
            .gap_4()
            .child(dir_section(
                "convert-dir",
                &self.dir,
                list,
                cx.listener(|_, _, _, cx| super::pick_dir(cx, |this: &mut Self, dir, cx| this.set_dir(dir, cx))),
                cx.listener(|this, _, _, cx| this.refresh(cx)),
                cx,
            ))
            .child(template_section);

        let selected = self.files.selected_count();
        let summary = if self.files.is_empty() {
            "当前目录中没有 SRT 文件".to_owned()
        } else if selected == 0 {
            "请至少勾选一个文件".to_owned()
        } else {
            format!(
                "将 {selected} 个 SRT 转换为「文件名.converted.ass」{}",
                super::excluded_note(self.files.len() - selected)
            )
        };

        super::accept_drop(
            page(
                "SRT 转 ASS",
                "将勾选的 SRT 字幕转换为 ASS，斜体、粗体、颜色、定位等标签会一并转换；子目录中的文件需勾选后才会处理。也可以把文件夹拖进窗口。",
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
                    this.set_dir(dir, cx);
                }
            },
        )
    }
}
