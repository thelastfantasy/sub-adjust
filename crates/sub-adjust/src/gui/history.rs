//! 更新历史对话框：点击侧边栏底部的版本号打开，按版本从新到旧列出嵌入程序的 `CHANGELOG.md`。
//! 打开时滚动到当前版本；一键更新重启后的"已更新到 x.y.z"通知也打开这里。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ScrollHandle, SharedString, Window, div, px};

use crate::changelog::{self, Entry};
use crate::update;

/// 嵌入程序的更新历史中有没有当前版本。
pub(super) fn has_current_version() -> bool {
    changelog::position(&changelog::parse(changelog::CHANGELOG), update::CURRENT_VERSION).is_some()
}

/// 打开更新历史，滚动到当前版本的条目（没有时停在最上面）。
pub(super) fn open(window: &mut Window, cx: &mut App) {
    let entries = changelog::parse(changelog::CHANGELOG);
    let current = changelog::position(&entries, update::CURRENT_VERSION);
    let notes: Vec<SharedString> = entries.iter().map(|e| e.notes.clone().into()).collect();
    let scroll = ScrollHandle::new();
    if let Some(ix) = current {
        scroll.scroll_to_top_of_item(ix);
    }
    window.open_dialog(cx, move |dialog, _, cx| {
        let list = if entries.is_empty() {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("没有更新历史。")
                .into_any_element()
        } else {
            // 边框放在外层，滚动时不会跟着内容移出视野；每个版本是滚动区域的直接子元素，便于定位
            div()
                .relative()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(
                    v_flex()
                        .id("history-list")
                        .h(px(400.))
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .children(
                            entries
                                .iter()
                                .enumerate()
                                .map(|(ix, entry)| entry_view(ix, entry, &notes[ix], current == Some(ix), cx)),
                        ),
                )
                .vertical_scrollbar(&scroll)
                .into_any_element()
        };
        dialog.title("更新历史").w(px(600.)).child(list).footer(
            DialogFooter::new().child(
                Button::new("close-history")
                    .primary()
                    .label("关闭")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            ),
        )
    });
}

/// 一个版本：版本号、日期、（当前版本标签）、更新说明。
fn entry_view(ix: usize, entry: &Entry, notes: &SharedString, current: bool, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .gap_2()
        .px_4()
        .py_3()
        .when(ix > 0, |el| el.border_t_1().border_color(theme.border))
        .when(current, |el| el.bg(theme.info.opacity(0.04)))
        .child(
            h_flex()
                .gap_2()
                .child(div().text_base().font_semibold().child(format!("v{}", entry.version)))
                .when_some(entry.date.clone(), |el, date| {
                    el.child(div().text_xs().text_color(theme.muted_foreground).child(date))
                })
                .when(current, |el| el.child(Tag::info().xsmall().child("当前版本"))),
        )
        .child(
            div()
                .text_sm()
                .child(TextView::markdown(("history-notes", ix), notes.clone())),
        )
}
