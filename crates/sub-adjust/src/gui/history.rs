//! 更新历史对话框：点击侧边栏底部的版本号打开，按版本从新到旧列出嵌入程序的 `CHANGELOG.md`。
//! 打开时滚动到当前版本；一键更新重启后的"已更新到 x.y.z"通知也打开这里。
//! 顶部有"检查更新"：立即走一次与后台定时检查相同的流程，发现新版本后由用户点"立即更新"才安装。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, ScrollHandle, SharedString, Window, div, px};

use super::MainView;
use super::updater::{self, CheckResult, Status};
use crate::changelog::{self, Entry};
use crate::update;

/// 嵌入程序的更新历史中有没有当前版本。
pub(super) fn has_current_version() -> bool {
    changelog::position(&changelog::parse(changelog::CHANGELOG), update::CURRENT_VERSION).is_some()
}

/// 打开更新历史，滚动到当前版本的条目（没有时停在最上面）。
pub(super) fn open(view: Entity<MainView>, window: &mut Window, cx: &mut App) {
    view.update(cx, |view, _| view.check.reset());
    let entries = changelog::parse(changelog::CHANGELOG);
    let current = changelog::position(&entries, update::CURRENT_VERSION);
    let notes: Vec<SharedString> = entries.iter().map(|e| e.notes.clone().into()).collect();
    let scroll = ScrollHandle::new();
    if let Some(ix) = current {
        scroll.scroll_to_top_of_item(ix);
    }
    window.open_dialog(cx, move |dialog, _, cx| {
        let status = check_status(&view, cx);
        // 有状态卡片时列表矮一些，对话框在默认大小的窗口里放得下
        let list_h = if status.is_some() { 300. } else { 400. };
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
                        .h(px(list_h))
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
        let checking = matches!(view.read(cx).check.result(), CheckResult::Checking);
        let installing = view.read(cx).update.is_installing();
        let check_view = view.clone();
        let header = h_flex()
            .justify_between()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("当前版本 {}", update::CURRENT_VERSION)),
            )
            .child(
                Button::new("check-update")
                    .outline()
                    .small()
                    .icon(Icon::new(IconName::RefreshCw))
                    .label("检查更新")
                    .loading(checking)
                    .disabled(checking || installing)
                    .on_click(move |_, window, cx| updater::check_now(check_view.clone(), window, cx)),
            );
        dialog
            .title("更新历史")
            .w(px(600.))
            .child(v_flex().gap_3().child(header).children(status).child(list))
            .footer(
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

/// 提示卡片的语气。
#[derive(Clone, Copy)]
enum Tone {
    Accent,
    Progress,
    Success,
    Danger,
}

/// 检查更新的状态卡片：有新版本 / 正在更新 / 更新失败（来自 [`Status`]，后台发现的新版本也显示），
/// 否则是这次"检查更新"的结果；什么都没有时为 `None`。
fn check_status(view: &Entity<MainView>, cx: &App) -> Option<AnyElement> {
    let main = view.read(cx);
    let busy = main.busy(cx);
    let close_then = |view: &Entity<MainView>, f: fn(Entity<MainView>, &mut Window, &mut App)| {
        let view = view.clone();
        move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            window.close_dialog(cx);
            f(view.clone(), window, cx);
        }
    };
    let install = |view: &Entity<MainView>| {
        let view = view.clone();
        move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            window.close_dialog(cx);
            view.update(cx, |view, cx| updater::install(view, window, cx));
        }
    };
    let card = match &main.update {
        Status::Installing { .. } => card(Tone::Progress, "正在更新…", Some("完成后会自动重启".into()), cx),
        Status::Failed { error, .. } => card(
            Tone::Danger,
            "更新失败，已恢复为当前版本",
            Some(short(error).into()),
            cx,
        )
        .child(actions().child(primary("retry-install", "重试", busy).on_click(install(view)))),
        Status::Available { update, .. } => card(
            Tone::Accent,
            format!("发现新版本 {}", update.version),
            Some(if busy {
                "已在后台下载完成。正在处理字幕，处理完成后即可更新。".into()
            } else {
                "已在后台下载完成。点「立即更新」后自动替换并重启，当前的页面、目录和输入内容都会保留。".into()
            }),
            cx,
        )
        .child(
            actions()
                .child(link("view-update-notes", "查看更新内容").on_click(close_then(view, updater::open_dialog)))
                .child(primary("install-update", "立即更新", busy).on_click(install(view))),
        ),
        Status::Manual { update, .. } => {
            let manual = update.clone();
            let notes_view = view.clone();
            card(
                Tone::Accent,
                format!("发现新版本 {}", update.version),
                Some("当前的安装方式不能一键更新，请用包管理器更新，或重新下载新版本。".into()),
                cx,
            )
            .child(
                actions()
                    .child(
                        link("view-manual-notes", "查看更新内容").on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            updater::open_manual_dialog(notes_view.clone(), manual.clone(), window, cx);
                        }),
                    )
                    .child(
                        primary("open-releases", "前往下载", false)
                            .on_click(|_, _, cx| cx.open_url(update::RELEASES_URL)),
                    ),
            )
        }
        Status::Idle => match main.check.result() {
            CheckResult::None | CheckResult::Found => return None,
            CheckResult::Checking => card(
                Tone::Progress,
                "正在检查更新…",
                Some("发现新版本时会先在后台下载，不会自动安装。".into()),
                cx,
            ),
            CheckResult::UpToDate => card(
                Tone::Success,
                "已是最新版本",
                Some(format!("当前版本 {} 已是最新。", update::CURRENT_VERSION).into()),
                cx,
            ),
            CheckResult::Unavailable(reason) => card(Tone::Accent, "目前不能更新", Some(short(reason).into()), cx)
                .child(actions().child(retry_check(view))),
            CheckResult::Failed(error) => card(Tone::Danger, "检查更新失败", Some(short(error).into()), cx)
                .child(actions().child(retry_check(view))),
        },
    };
    Some(card.into_any_element())
}

fn retry_check(view: &Entity<MainView>) -> Button {
    let view = view.clone();
    link("retry-check", "重试").on_click(move |_, window, cx| updater::check_now(view.clone(), window, cx))
}

fn actions() -> gpui_kit::Div {
    h_flex().gap_3().pl(px(22.)).pt_1()
}

fn link(id: &'static str, label: &'static str) -> Button {
    Button::new(id).link().small().label(label)
}

fn primary(id: &'static str, label: &'static str, disabled: bool) -> Button {
    Button::new(id).primary().small().label(label).disabled(disabled)
}

fn card(tone: Tone, title: impl Into<SharedString>, detail: Option<SharedString>, cx: &App) -> gpui_kit::Div {
    let theme = cx.theme();
    let (color, icon): (Hsla, IconName) = match tone {
        Tone::Accent => (theme.info, IconName::Info),
        Tone::Progress => (theme.muted_foreground, IconName::LoaderCircle),
        Tone::Success => (theme.success, IconName::CircleCheck),
        Tone::Danger => (theme.danger, IconName::CircleAlert),
    };
    let border = match tone {
        Tone::Progress => theme.border,
        _ => color.opacity(0.45),
    };
    v_flex()
        .w_full()
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(color.opacity(0.06))
        .child(
            h_flex()
                .gap_1p5()
                .child(Icon::new(icon).small().text_color(color))
                .child(div().text_sm().font_semibold().child(title.into())),
        )
        .when_some(detail, |el, detail| {
            el.child(
                div()
                    .pl(px(22.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(detail),
            )
        })
}

/// 错误原因可能很长（每个下载源一行），只显示前几行。
fn short(text: &str) -> String {
    const MAX_LINES: usize = 2;
    const MAX_CHARS: usize = 160;
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut out: Vec<String> = lines
        .iter()
        .take(MAX_LINES)
        .map(|line| {
            if line.chars().count() > MAX_CHARS {
                line.chars().take(MAX_CHARS).chain(std::iter::once('…')).collect()
            } else {
                (*line).to_owned()
            }
        })
        .collect();
    if lines.len() > MAX_LINES {
        out.push(format!("……（另有 {} 行，见 update.log）", lines.len() - MAX_LINES));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_errors_are_shortened() {
        assert_eq!(short("a\n\nb"), "a\nb");
        let many = (0..6)
            .map(|i| format!("source{i}: timeout"))
            .collect::<Vec<_>>()
            .join("\n");
        let out = short(&many);
        assert_eq!(out.lines().count(), 3);
        assert!(out.ends_with("update.log）"), "{out}");
        assert_eq!(short(&"x".repeat(200)).chars().count(), 161);
    }
}
