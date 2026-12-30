use std::path::PathBuf;

use super::controls::Checkbox;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FontWeight, KeyDownEvent, Window, div, px, relative};
use subtitle_core::Shift;
use subtitle_core::filter::Layers;

use super::help::{Block, Help};
use super::selection::FileSelection;
use super::state::AdjustState;
use super::{action_button, dir_section, field, field_help, notify_error, page, section};
use crate::jobs;

/// 滑块两端对应的偏移量（秒）：左端提前 30 秒，右端延后 30 秒。
/// 常见的字幕与视频错位在几秒到几十秒之间；范围再大，每个像素对应的时间太多，拖动不好控制。
/// 更大的值直接在输入框中填写，滑块停在端点。
const SLIDER_RANGE: f64 = 30.;
/// 拖动与方向键的步进（秒）。PageUp / PageDown 为 10 步（1 秒）。
const SLIDER_STEP: f64 = 0.1;
/// Shift + 方向键的微调步进（秒）。
const FINE_STEP: f64 = 0.01;
/// 输入框两侧的微调按钮：元素 id、文字、悬停提示、调整量（秒）。
const NUDGES: [(&str, &str, &str, f64); 4] = [
    ("offset-minus-1", "−1", "往提前方向调 1 秒", -1.),
    ("offset-minus-0.1", "−0.1", "往提前方向调 0.1 秒", -0.1),
    ("offset-plus-0.1", "+0.1", "往延后方向调 0.1 秒", 0.1),
    ("offset-plus-1", "+1", "往延后方向调 1 秒", 1.),
];

pub struct AdjustPage {
    dir: PathBuf,
    files: FileSelection,
    /// 带符号的偏移量（秒）：正数延后，负数提前。
    offset: Entity<InputState>,
    /// 与偏移量输入框联动的滑块：0 在中间，左负（提前）右正（延后）。
    slider: Entity<SliderState>,
    layers: Entity<InputState>,
    styles: Entity<InputState>,
    skip_comments: bool,
    running: bool,
}

impl AdjustPage {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let offset = cx.new(|cx| InputState::new(window, cx).default_value("10.5"));
        let slider = cx.new(|_| {
            SliderState::new()
                .min(-SLIDER_RANGE as f32)
                .max(SLIDER_RANGE as f32)
                .step(SLIDER_STEP as f32)
                .default_value(10.5)
        });
        // 手动输入时让滑块跟上，并刷新底部的操作说明（程序写入输入框不会触发 Change）
        cx.subscribe_in(&offset, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.sync_slider(window, cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&slider, window, |this, _, event: &SliderEvent, window, cx| {
            if let SliderEvent::Change(value) = event {
                this.write_offset(value.end() as f64, window, cx);
            }
        })
        .detach();
        let mut files = FileSelection::tree(dir.clone());
        files.set_files(super::scan(&dir, jobs::ALL_FORMATS));
        Self {
            files,
            dir,
            offset,
            slider,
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
            advance: false,
            layers: self.layers.read(cx).value().to_string(),
            styles: self.styles.read(cx).value().to_string(),
            skip_comments: self.skip_comments,
        }
    }

    /// 恢复自动更新重启前的状态（目录已在创建时设置）。
    pub fn restore(&mut self, state: &AdjustState, window: &mut Window, cx: &mut Context<Self>) {
        self.files.restore(&state.selection);
        self.skip_comments = state.skip_comments;
        super::set_input(&self.offset, &legacy_offset(&state.offset, state.advance), window, cx);
        super::set_input(&self.layers, &state.layers, window, cx);
        super::set_input(&self.styles, &state.styles, window, cx);
        self.sync_slider(window, cx);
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

    /// 输入框中的偏移量（秒）：正数延后，负数提前。
    fn offset_secs(&self, cx: &App) -> Option<f64> {
        parse_offset(&self.offset.read(cx).value())
    }

    /// 按输入框摆放滑块；超出滑块范围时停在端点，不改动输入的值。
    fn sync_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(secs) = self.offset_secs(cx) else {
            return;
        };
        let value = secs.clamp(-SLIDER_RANGE, SLIDER_RANGE) as f32;
        self.slider.update(cx, |state, cx| state.set_value(value, window, cx));
    }

    /// 把 `secs` 写入输入框（保留到 0.01 秒）。
    fn write_offset(&mut self, secs: f64, window: &mut Window, cx: &mut Context<Self>) {
        super::set_input(&self.offset, &format_offset(secs), window, cx);
        cx.notify();
    }

    /// 微调按钮：在输入框当前值上加减（输入无效时从 0 开始），滑块跟着移动。
    fn nudge(&mut self, delta: f64, window: &mut Window, cx: &mut Context<Self>) {
        let secs = round_centis(self.offset_secs(cx).unwrap_or(0.) + delta);
        self.write_offset(secs, window, cx);
        self.sync_slider(window, cx);
    }

    /// 滑块获得焦点时按 Shift + 方向键，以 0.01 秒微调（不带 Shift 的方向键由滑块自己按 0.1 秒步进）。
    fn fine_tune(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = &event.keystroke.modifiers;
        if !modifiers.shift || modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        let delta = match event.keystroke.key.as_str() {
            "right" | "up" => FINE_STEP,
            "left" | "down" => -FINE_STEP,
            _ => return,
        };
        let current = self.slider.read(cx).value().end() as f64;
        let value = round_centis((current + delta).clamp(-SLIDER_RANGE, SLIDER_RANGE));
        self.slider
            .update(cx, |state, cx| state.set_value(value as f32, window, cx));
        self.write_offset(value, window, cx);
        cx.stop_propagation();
    }

    fn summary(&self, cx: &Context<Self>) -> String {
        let selected = self.files.selected_count();
        match self.offset_secs(cx) {
            _ if self.files.is_empty() => "当前目录中没有字幕文件".into(),
            _ if selected == 0 => "请至少勾选一个文件".into(),
            Some(secs) if round_centis(secs) == 0. => "偏移量为 0，处理后时间不变".into(),
            Some(secs) => format!(
                "将 {selected} 个文件{} {} 秒，并覆盖原文件{}",
                direction(secs),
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
        let shift = Shift::from_secs(offset);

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

static OFFSET_HELP: Help = Help {
    title: "偏移量怎么调？",
    blocks: &[
        Block::Text("在输入框里填写秒数：**正数延后、负数提前**，输入框右边会显示当前的方向。"),
        Block::Example("例如提前 2.5 秒：", "-2.5"),
        Block::Text("也可以**拖动滑块**：从中间的 0 **往左拉是提前、往右拉是延后**，深色条的长短就是偏移的多少。"),
        Block::Bullet("**−1 / −0.1 / +0.1 / +1** 按钮每次调 1 秒或 0.1 秒，减是往提前方向，加是往延后方向。"),
        Block::Text("点一下滑块后，还可以用键盘微调："),
        Block::Keys(&[
            ("← →", "每次 0.1 秒"),
            ("Shift + ← →", "每次 0.01 秒"),
            ("PageUp PageDown", "每次 1 秒"),
        ]),
        Block::Bullet("滑块范围是前后 30 秒。更大的偏移量请**直接在输入框里填写**，滑块会停在端点。"),
    ],
};

static LAYER_HELP: Help = Help {
    title: "图层（Layer）是什么？",
    blocks: &[
        Block::Text("ASS / SSA 字幕的每一行都带一个图层编号。同一时间有多行字幕叠在画面上时，按图层决定谁盖住谁："),
        Block::LayerDiagram,
        Block::Bullet("**数字大的在上层**，会盖住数字小的。"),
        Block::Example("只调整某几层：填写图层编号，用逗号分隔，例如", "0,1,2"),
        Block::Bullet("**留空**表示调整全部图层。"),
    ],
};

static STYLE_HELP: Help = Help {
    title: "样式（Style）是什么？",
    blocks: &[
        Block::Text(
            "样式是字幕行套用的一组格式（字体、字号、颜色、位置等）的名字，可以在 Aegisub 的样式管理器里看到。",
        ),
        Block::Example("只调整某些样式：填写样式名，用逗号分隔，例如", "Default,Sign"),
        Block::Bullet("样式名**不区分大小写**；**留空**表示全部样式。"),
        Block::Bullet("同时填写图层和样式时，只调整**两者都符合**的行。"),
    ],
};

static COMMENT_HELP: Help = Help {
    title: "注释行（Comment）是什么？",
    blocks: &[
        Block::Text("在 Aegisub 里标为注释的行，**播放时不显示**，常用来保留原文、翻译备注或暂时停用的字幕。"),
        Block::Example("在字幕文件里，注释行以这个开头：", "Comment:"),
        Block::Bullet("**勾选**：注释行的时间保持不变，只调整会显示的字幕。"),
        Block::Bullet("**不勾选**（默认）：注释行和普通字幕一起平移。"),
    ],
};

/// 偏移量保留到 0.01 秒，去掉浮点误差（例如 10.100000381 → 10.1）。
fn round_centis(secs: f64) -> f64 {
    (secs * 100.).round() / 100.
}

/// 解析输入框中的偏移量，全角或 Unicode 的正负号也接受。
fn parse_offset(text: &str) -> Option<f64> {
    text.trim()
        .replace(['−', '－'], "-")
        .replace('＋', "+")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// 写入输入框的文字：保留到 0.01 秒，不出现 -0。
fn format_offset(secs: f64) -> String {
    let secs = round_centis(secs);
    if secs == 0. { "0".into() } else { secs.to_string() }
}

fn direction(secs: f64) -> &'static str {
    match round_centis(secs) {
        s if s > 0. => "延后",
        s if s < 0. => "提前",
        _ => "不偏移",
    }
}

/// 旧版本保存的状态里偏移量是正数、方向单独存放；换算成带符号的偏移量。
fn legacy_offset(offset: &str, advance: bool) -> String {
    match parse_offset(offset) {
        Some(secs) if advance => format_offset(-secs),
        _ => offset.to_owned(),
    }
}

impl AdjustPage {
    /// 输入框与两侧的微调按钮，右边显示当前方向。
    fn offset_input(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let secs = self.offset_secs(cx);
        let nudge = |(id, label, tooltip, delta): (&'static str, &'static str, &'static str, f64)| {
            Button::new(id)
                .outline()
                .label(label)
                .tooltip(tooltip)
                .on_click(cx.listener(move |this, _, window, cx| this.nudge(delta, window, cx)))
        };
        h_flex()
            .gap_2()
            .child(nudge(NUDGES[0]))
            .child(nudge(NUDGES[1]))
            .child(
                div()
                    .w(px(112.))
                    .flex_none()
                    .child(Input::new(&self.offset).suffix(div().text_sm().child("秒"))),
            )
            .child(nudge(NUDGES[2]))
            .child(nudge(NUDGES[3]))
            .when_some(secs, |row, secs| {
                row.child(
                    div()
                        .pl_1()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .when(round_centis(secs) == 0., |d| d.text_color(cx.theme().muted_foreground))
                        .child(direction(secs)),
                )
            })
    }

    /// 偏移量滑块：0 在中间，深色条从 0 延伸到滑块位置；下方是刻度说明。
    /// 组件自带的填充条总是从最左端开始，这里把它设为透明，自己画轨道和填充。
    fn offset_slider(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let bar = theme.tokens.slider_bar;
        let value = self.slider.read(cx).value().end();
        let fraction = |v: f32| (v / SLIDER_RANGE as f32 + 1.) / 2.;
        let (from, to) = if value < 0. {
            (fraction(value), 0.5)
        } else {
            (0.5, fraction(value))
        };
        // 与组件的轨道（高 24px、中间 6px 的条）对齐
        let track = || div().absolute().top(px(9.)).h_1p5().rounded_full();
        v_flex()
            .id("offset-slider")
            .w_full()
            .gap_0p5()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.fine_tune(event, window, cx)))
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(track().left_0().right_0().bg(bar.opacity(0.2)))
                    .child(track().left(relative(from)).right(relative(1. - to)).bg(bar))
                    .child(
                        div()
                            .absolute()
                            .left(relative(0.5))
                            .ml(px(-1.))
                            .top(px(5.))
                            .w(px(2.))
                            .h(px(14.))
                            .rounded_full()
                            .bg(theme.muted_foreground),
                    )
                    .child(
                        Slider::new(&self.slider)
                            .bg(theme.transparent)
                            .text_color(bar)
                            .accessibility_label("偏移量滑块"),
                    ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("← 提前 {SLIDER_RANGE} 秒"))
                    .child("0")
                    .child(format!("延后 {SLIDER_RANGE} 秒 →")),
            )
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
                    v_flex().gap_3().child(field_help(
                        "偏移量",
                        &OFFSET_HELP,
                        v_flex()
                            .gap_3()
                            .child(self.offset_input(cx))
                            .child(self.offset_slider(cx)),
                    )),
                ),
            )
            .child(
                section("范围（仅 ASS / SSA）").child(
                    v_flex()
                        .gap_3()
                        .child(field_help("图层", &LAYER_HELP, Input::new(&self.layers)))
                        .child(field_help("样式", &STYLE_HELP, Input::new(&self.styles)))
                        .child(field(
                            "",
                            h_flex()
                                .gap_1()
                                .child(
                                    Checkbox::new("skip-comments")
                                        .label("不调整注释行（Comment）")
                                        .checked(self.skip_comments)
                                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                            this.skip_comments = *checked;
                                            cx.notify();
                                        })),
                                )
                                .child(super::help::help_button("注释行", &COMMENT_HELP)),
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

#[cfg(test)]
mod tests {
    use super::{direction, format_offset, legacy_offset, parse_offset, round_centis};

    #[test]
    fn rounds_slider_values_to_centiseconds() {
        assert_eq!(round_centis(10.1_f32 as f64), 10.1);
        assert_eq!(round_centis(-18.299999), -18.3);
        assert_eq!(round_centis(10.3 - 0.01 * 3.), 10.27);
        assert_eq!(round_centis(-0.001).abs().to_string(), "0");
    }

    #[test]
    fn offset_is_signed() {
        assert_eq!(parse_offset(" 10.5 "), Some(10.5));
        assert_eq!(parse_offset("-2.5"), Some(-2.5));
        assert_eq!(parse_offset("−2.5"), Some(-2.5));
        assert_eq!(parse_offset("＋1"), Some(1.));
        assert_eq!(parse_offset("abc"), None);
        assert_eq!(parse_offset("inf"), None);
        assert_eq!(direction(10.5), "延后");
        assert_eq!(direction(-0.01), "提前");
        assert_eq!(direction(0.001), "不偏移");
    }

    #[test]
    fn formats_offsets_for_the_input() {
        assert_eq!(format_offset(10.1_f32 as f64), "10.1");
        assert_eq!(format_offset(-18.3), "-18.3");
        assert_eq!(format_offset(-0.001), "0");
        assert_eq!(format_offset(10.5 - 1. - 0.1), "9.4");
    }

    #[test]
    fn restores_direction_saved_by_older_versions() {
        assert_eq!(legacy_offset("10.5", false), "10.5");
        assert_eq!(legacy_offset("10.5", true), "-10.5");
        // 旧版本里填负数并选「提前」，实际是延后
        assert_eq!(legacy_offset("-3", true), "3");
        assert_eq!(legacy_offset("abc", true), "abc");
    }
}
