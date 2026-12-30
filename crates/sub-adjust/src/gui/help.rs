//! 表单项旁的"?"说明按钮与弹出的说明卡片。
//!
//! 点击问号（触控板轻点同样有效），或用 Tab 聚焦后按 Enter / 空格弹出；Esc 或点别处关闭。
//! 卡片宽度固定，靠近窗口边缘时由 Popover 收回到窗口内。

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, FontWeight, HighlightStyle, SharedString, StyledText, div, px};

/// 说明卡片中的一块内容。
pub enum Block {
    /// 段落，`**` 包住的部分加粗。
    Text(&'static str),
    /// 分点，`**` 包住的部分加粗。
    Bullet(&'static str),
    /// 分点 + 等宽的示例，例如"例如 `0,1,2`"。
    Example(&'static str, &'static str),
    /// 快捷键表：每行是空格分隔的按键（单独的 `+` 表示组合键）与作用。
    Keys(&'static [(&'static str, &'static str)]),
    /// 图层叠加示意图。
    LayerDiagram,
}

pub struct Help {
    pub title: &'static str,
    pub blocks: &'static [Block],
}

/// 问号按钮，点击弹出 `help`。
pub fn help_button(id: &'static str, help: &'static Help) -> impl IntoElement {
    Popover::new(id)
        .trigger(
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(IconName::CircleQuestionMark)
                .tooltip("查看说明"),
        )
        .content(move |_, _, cx| card(help, cx))
}

fn card(help: &Help, cx: &App) -> Div {
    v_flex()
        .w(px(340.))
        .gap_2()
        .text_sm()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(help.title))
        .children(help.blocks.iter().map(|block| render_block(block, cx)))
}

fn render_block(block: &Block, cx: &App) -> AnyElement {
    match block {
        Block::Text(text) => div().whitespace_normal().child(rich(text)).into_any_element(),
        Block::Bullet(text) => bullet(rich(text).into_any_element(), cx),
        Block::Example(text, code) => bullet(
            h_flex()
                .flex_wrap()
                .gap_1()
                .child(*text)
                .child(code_chip(code, cx))
                .into_any_element(),
            cx,
        ),
        Block::Keys(rows) => v_flex()
            .gap_1()
            .children(rows.iter().map(|(keys, action)| {
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .w(px(170.))
                            .flex_none()
                            .gap_1()
                            .children(keys.split(' ').map(|key| {
                                if key == "+" {
                                    div().text_xs().child("+")
                                } else {
                                    code_chip(key, cx)
                                }
                            })),
                    )
                    .child(*action)
            }))
            .into_any_element(),
        Block::LayerDiagram => layer_diagram(cx).into_any_element(),
    }
}

fn bullet(content: AnyElement, cx: &App) -> AnyElement {
    h_flex()
        .items_start()
        .gap_2()
        .child(div().text_color(cx.theme().muted_foreground).child("•"))
        .child(div().flex_1().min_w_0().whitespace_normal().child(content))
        .into_any_element()
}

fn code_chip(code: &'static str, cx: &App) -> Div {
    div()
        .px_1p5()
        .rounded_sm()
        .bg(cx.theme().muted)
        .border_1()
        .border_color(cx.theme().border)
        .font_family(cx.theme().mono_font_family.clone())
        .text_xs()
        .child(code)
}

/// 图层 0 与图层 1 部分重叠，图层 1 盖在上面。
fn layer_diagram(cx: &App) -> Div {
    let theme = cx.theme();
    let layer = |label: &'static str| {
        div()
            .absolute()
            .w(px(150.))
            .h(px(40.))
            .px_2()
            .pt_1()
            .rounded_md()
            .border_1()
            .text_xs()
            .child(label)
    };
    h_flex().justify_center().py_1().child(
        div()
            .relative()
            .w(px(230.))
            .h(px(64.))
            .child(
                layer("图层 0（下层）")
                    .left_0()
                    .top_0()
                    .bg(theme.secondary)
                    .border_color(theme.border)
                    .text_color(theme.secondary_foreground),
            )
            .child(
                layer("图层 1（上层）")
                    .left(px(80.))
                    .top(px(24.))
                    .bg(theme.primary)
                    .border_color(theme.primary)
                    .text_color(theme.primary_foreground),
            ),
    )
}

/// 把 `**粗体**` 标记转成带加粗高亮的文字。
fn rich(text: &str) -> StyledText {
    let (plain, bold) = parse_bold(text);
    StyledText::new(SharedString::from(plain)).with_highlights(bold.into_iter().map(|range| {
        (
            range,
            HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )
    }))
}

fn parse_bold(text: &str) -> (String, Vec<Range<usize>>) {
    let mut plain = String::with_capacity(text.len());
    let mut bold = Vec::new();
    for (ix, part) in text.split("**").enumerate() {
        let start = plain.len();
        plain.push_str(part);
        if ix % 2 == 1 && !part.is_empty() {
            bold.push(start..plain.len());
        }
    }
    (plain, bold)
}

#[cfg(test)]
mod tests {
    use super::parse_bold;

    #[test]
    fn bold_markers() {
        assert_eq!(parse_bold("无标记"), ("无标记".into(), vec![]));
        let (plain, bold) = parse_bold("数字**大的**在上层");
        assert_eq!(plain, "数字大的在上层");
        assert_eq!(&plain[bold[0].clone()], "大的");
    }
}
