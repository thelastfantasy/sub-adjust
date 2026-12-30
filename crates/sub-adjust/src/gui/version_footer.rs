//! 侧边栏底部的"版本与更新"区域：可选的提示卡片、命令行帮助 / 反馈问题、当前版本号（点击查看更新历史）。
//!
//! 提示卡片由 [`Notice`] 描述，与更新方式无关：一键更新见 [`super::updater::notice`]；
//! 其他来源（例如包管理器安装的版本只提示、不安装）构造自己的 `Notice` 传给 [`footer`] 即可。

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, Window, div, px};

use super::{ISSUES_URL, MainView, history, show_cli_help};

/// 提示的语气，决定圆点与边框的颜色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    /// 有新版本等需要用户留意的消息。
    Accent,
    /// 正在进行中，不需要操作。
    Progress,
    /// 出错。
    Danger,
}

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// 卡片中的按钮。
pub(super) struct Action {
    label: SharedString,
    on_click: Handler,
}

/// 侧边栏底部的一条提示：标题（如"有新版本 2.5.0"）、可选的说明与按钮。
pub(super) struct Notice {
    tone: Tone,
    title: SharedString,
    detail: Option<SharedString>,
    action: Option<Action>,
}

impl Notice {
    pub(super) fn new(tone: Tone, title: impl Into<SharedString>) -> Self {
        Self {
            tone,
            title: title.into(),
            detail: None,
            action: None,
        }
    }

    pub(super) fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub(super) fn action(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some(Action {
            label: label.into(),
            on_click: Rc::new(on_click),
        });
        self
    }

    fn render(self, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let color = match self.tone {
            Tone::Accent => theme.info,
            Tone::Progress => theme.muted_foreground,
            Tone::Danger => theme.danger,
        };
        let border = match self.tone {
            Tone::Progress => theme.border,
            _ => color.opacity(0.45),
        };
        v_flex()
            .w_full()
            .gap_0p5()
            .px_2p5()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(border)
            .bg(color.opacity(0.06))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(div().size(px(6.)).flex_none().rounded_full().bg(color))
                    .child(div().text_xs().font_semibold().child(self.title)),
            )
            .when_some(self.detail, |el, detail| {
                el.child(
                    div()
                        .pl(px(12.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(detail),
                )
            })
            .when_some(self.action, |el, action| {
                let on_click = action.on_click;
                el.child(
                    h_flex().pl(px(12.)).pt_0p5().child(
                        Button::new("version-notice-action")
                            .link()
                            .xsmall()
                            .text_color(color)
                            .label(action.label)
                            .on_click(move |_, window, cx| on_click(window, cx)),
                    ),
                )
            })
    }
}

/// 侧边栏底部：提示卡片（有时）、命令行帮助、反馈问题、版本号（点击打开更新历史）。
pub(super) fn footer(notice: Option<Notice>, view: Entity<MainView>, cx: &App) -> impl IntoElement {
    v_flex()
        .w_full()
        .gap_2()
        .when_some(notice, |el, notice| el.child(notice.render(cx)))
        .child(
            v_flex()
                .items_start()
                .child(
                    Button::new("cli-help")
                        .ghost()
                        .small()
                        .icon(Icon::new(IconName::SquareTerminal))
                        .label("命令行帮助")
                        .on_click(|_, window, cx| show_cli_help(window, cx)),
                )
                .child(
                    Button::new("feedback")
                        .ghost()
                        .small()
                        .icon(Icon::new(IconName::Github))
                        .label("反馈问题")
                        .on_click(|_, _, cx| cx.open_url(ISSUES_URL)),
                ),
        )
        .child(
            h_flex().child(
                Button::new("version-history")
                    .ghost()
                    .xsmall()
                    .text_color(cx.theme().muted_foreground)
                    .label(concat!("sub-adjust v", env!("CARGO_PKG_VERSION")))
                    .tooltip("查看更新历史")
                    .on_click(move |_, window, cx| history::open(view.clone(), window, cx)),
            ),
        )
}
