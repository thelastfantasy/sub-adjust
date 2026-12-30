//! 界面中的一键更新：后台发现并下载好新版本后，侧边栏底部出现"有新版本"，
//! 点开查看更新内容，点"立即更新"才替换文件并重启；用户不点就一直不更新。

use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, SharedString, Window, div, px};

use super::version_footer::{Notice, Tone};
use super::{MainView, RESTARTING, blocking, history, state};
use crate::update::{self, Available, Manual, Outcome};

/// 更新的状态。
#[derive(Debug, Default)]
pub(super) enum Status {
    #[default]
    Idle,
    /// 新版本已下载并校验；`dismissed` 表示用户点了"稍后"，本次运行不再提醒这个版本。
    Available { update: Available, dismissed: bool },
    /// 用户点了"立即更新"，正在替换文件、启动新版本。
    Installing { update: Available },
    /// 替换或启动新版本失败（旧版本已恢复），可以重试。
    Failed { update: Available, error: String },
    /// 有新版本，但当前安装方式（deb 等）不能一键更新，只提示用户自己更新。
    Manual { update: Manual, dismissed: bool },
}

/// 侧边栏中的提醒。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Badge {
    Available(String),
    Installing,
    Failed,
}

impl Status {
    /// 后台检查发现了新版本（已下载好）。同一版本保留用户"稍后"的选择，更新的版本重新提醒。
    pub(super) fn offer(&mut self, update: Available) {
        match self {
            Status::Installing { .. } => {}
            Status::Available { update: current, .. } | Status::Failed { update: current, .. }
                if current.version == update.version =>
            {
                *current = update;
            }
            _ => {
                *self = Status::Available {
                    update,
                    dismissed: false,
                }
            }
        }
    }

    /// 发现了需要用户自己更新的新版本。同一版本保留用户"稍后"的选择。
    pub(super) fn offer_manual(&mut self, update: Manual) {
        if let Status::Manual { update: current, .. } = self
            && current.version == update.version
        {
            return;
        }
        *self = Status::Manual {
            update,
            dismissed: false,
        };
    }

    /// 用户点了"稍后"。
    pub(super) fn dismiss(&mut self) {
        *self = match std::mem::take(self) {
            Status::Available { update, .. } | Status::Failed { update, .. } => Status::Available {
                update,
                dismissed: true,
            },
            Status::Manual { update, .. } => Status::Manual {
                update,
                dismissed: true,
            },
            other => other,
        };
    }

    pub(super) fn badge(&self) -> Option<Badge> {
        match self {
            Status::Available { dismissed: true, .. } | Status::Manual { dismissed: true, .. } | Status::Idle => None,
            Status::Available { update, .. } => Some(Badge::Available(update.version.clone())),
            Status::Manual { update, .. } => Some(Badge::Available(update.version.clone())),
            Status::Installing { .. } => Some(Badge::Installing),
            Status::Failed { .. } => Some(Badge::Failed),
        }
    }

    pub(super) fn is_installing(&self) -> bool {
        matches!(self, Status::Installing { .. })
    }

    /// 用户点了"立即更新"：返回要安装的更新。只有这里会进入安装流程。
    pub(super) fn begin_install(&mut self) -> Option<Available> {
        match std::mem::take(self) {
            Status::Available { update, .. } | Status::Failed { update, .. } => {
                *self = Status::Installing { update: update.clone() };
                Some(update)
            }
            other => {
                *self = other;
                None
            }
        }
    }

    pub(super) fn install_failed(&mut self, error: String) {
        *self = match std::mem::take(self) {
            Status::Installing { update } => Status::Failed { update, error },
            other => other,
        };
    }

    fn update(&self) -> Option<&Available> {
        match self {
            Status::Idle | Status::Manual { .. } => None,
            Status::Available { update, .. } | Status::Installing { update } | Status::Failed { update, .. } => {
                Some(update)
            }
        }
    }
}

/// 后台检查：启动 10 秒后检查一次，之后每 6 小时一次。发现新版本只下载并显示提醒，不安装。
pub(super) fn start(window: &mut Window, cx: &mut Context<MainView>) {
    let config = match update::Config::from_env() {
        Ok(config) => config,
        Err(reason) => return log::info!("不检查更新：{reason}"),
    };
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(Duration::from_secs(10)).await;
        loop {
            let Ok(installing) = this.update(cx, |view, _| view.update.is_installing()) else {
                return;
            };
            if !installing {
                let cfg = config.clone();
                match blocking(cx, move || update::prepare(&cfg)).await {
                    Some(Ok(Outcome::Available(available))) => {
                        let _ = this.update(cx, |view, cx| {
                            view.update.offer(available);
                            cx.notify();
                        });
                    }
                    Some(Ok(Outcome::Manual(manual))) => {
                        update::log(&format!(
                            "有新版本 {}，但不能一键更新：{}",
                            manual.version, manual.reason
                        ));
                        let _ = this.update(cx, |view, cx| {
                            view.update.offer_manual(manual);
                            cx.notify();
                        });
                    }
                    Some(Ok(Outcome::UpToDate)) => update::log("已是最新版本"),
                    Some(Ok(Outcome::Skipped(reason))) => {
                        update::log(&format!("不自动更新：{reason}"));
                        return;
                    }
                    // 网络不通等情况不打扰用户，下次检查时再试
                    Some(Err(e)) => update::log(&format!("检查更新失败：{e:#}")),
                    None => update::log("更新线程异常退出"),
                }
            }
            cx.background_executor().timer(Duration::from_secs(6 * 3600)).await;
        }
    })
    .detach();
}

/// 侧边栏底部的提示卡片，没有可提示的状态时为 `None`。
pub(super) fn notice(view: &MainView, cx: &mut Context<MainView>) -> Option<Notice> {
    let entity = cx.entity();
    // 不能一键更新（deb 等）：只引导用户自己更新，点开可看更新内容，可以"稍后"
    if let Status::Manual {
        update,
        dismissed: false,
    } = &view.update
    {
        let update = update.clone();
        return Some(
            Notice::new(Tone::Accent, format!("有新版本 {}", update.version))
                .detail("请用包管理器更新，或重新下载")
                .action("前往下载", move |window, cx| {
                    open_manual_dialog(entity.clone(), update.clone(), window, cx)
                }),
        );
    }
    let open = move |window: &mut Window, cx: &mut App| open_dialog(entity.clone(), window, cx);
    Some(match view.update.badge()? {
        Badge::Available(version) => Notice::new(Tone::Accent, format!("有新版本 {version}"))
            .detail("已在后台下载完成")
            .action("查看并更新", open),
        Badge::Installing => Notice::new(Tone::Progress, "正在更新…").detail("完成后会自动重启"),
        Badge::Failed => Notice::new(Tone::Danger, "更新失败")
            .detail("已恢复为当前版本")
            .action("查看详情", open),
    })
}

/// 更新内容：Markdown，内容长时可滚动。
fn notes_view(id: &'static str, notes: &str, max_h: f32, cx: &App) -> AnyElement {
    if notes.trim().is_empty() {
        return div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("这一版没有附带更新说明。")
            .into_any_element();
    }
    // 边框放在外层，滚动时不会跟着内容移出视野
    div()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().border)
        .overflow_hidden()
        .child(
            div()
                .id(id)
                .max_h(px(max_h))
                .p_3()
                .text_sm()
                .child(TextView::markdown((id, 0usize), SharedString::from(notes.to_owned())))
                .overflow_y_scrollbar(),
        )
        .into_any_element()
}

/// 新版本详情：更新内容 + "稍后" / "立即更新"。内容随状态实时刷新（例如处理完字幕后按钮变为可用）。
fn open_dialog(view: Entity<MainView>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let main = view.read(cx);
        let busy = main.busy(cx);
        let Some(update) = main.update.update() else {
            return dialog.title("更新");
        };
        let failed = match &main.update {
            Status::Failed { error, .. } => Some(error.clone()),
            _ => None,
        };
        let muted = cx.theme().muted_foreground;
        let (hint, hint_color) = if let Some(error) = &failed {
            (format!("更新失败，已恢复为当前版本：{error}"), cx.theme().danger)
        } else if busy {
            ("正在处理字幕，处理完成后即可更新。".to_owned(), muted)
        } else {
            (
                "更新会自动完成并重启程序，当前的页面、目录和输入内容都会保留。".to_owned(),
                muted,
            )
        };
        let (later_view, install_view) = (view.clone(), view.clone());
        dialog
            .title(format!("新版本 {}", update.version))
            .w(px(560.))
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(format!("当前版本 {}", update::CURRENT_VERSION)),
                    )
                    .child(notes_view("update-notes", &update.notes, 320., cx))
                    .child(div().text_sm().text_color(hint_color).child(hint)),
            )
            .footer(
                DialogFooter::new()
                    .gap_2()
                    .child(
                        Button::new("update-later")
                            .outline()
                            .label("稍后")
                            .on_click(move |_, window, cx| {
                                later_view.update(cx, |view, cx| {
                                    view.update.dismiss();
                                    cx.notify();
                                });
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        Button::new("update-now")
                            .primary()
                            .label(if failed.is_some() { "重试" } else { "立即更新" })
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                install_view.update(cx, |view, cx| install(view, window, cx));
                            }),
                    ),
            )
    });
}

/// 不能一键更新的新版本：更新内容 + 原因 + "稍后" / "前往下载"，没有"立即更新"。
fn open_manual_dialog(view: Entity<MainView>, update: Manual, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let later_view = view.clone();
        dialog
            .title(format!("新版本 {}", update.version))
            .w(px(560.))
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(format!("当前版本 {}", update::CURRENT_VERSION)),
                    )
                    .child(notes_view("manual-update-notes", &update.notes, 280., cx))
                    .child(div().text_sm().child(
                        "当前的安装方式不能一键更新，请用包管理器更新（例如 sudo apt upgrade），或重新下载新版本。",
                    ))
                    .child(div().text_xs().text_color(muted).child(update.reason.clone())),
            )
            .footer(
                DialogFooter::new()
                    .gap_2()
                    .child(
                        Button::new("manual-update-later")
                            .outline()
                            .label("稍后")
                            .on_click(move |_, window, cx| {
                                later_view.update(cx, |view, cx| {
                                    view.update.dismiss();
                                    cx.notify();
                                });
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        Button::new("manual-update-download")
                            .primary()
                            .label("前往下载")
                            .on_click(|_, window, cx| {
                                cx.open_url(update::RELEASES_URL);
                                window.close_dialog(cx);
                            }),
                    ),
            )
    });
}

/// 替换文件并重启。新版本正常打开后本进程退出；失败时旧文件已恢复，提醒中可以重试。
fn install(view: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) {
    if view.busy(cx) {
        return;
    }
    let Some(update) = view.update.begin_install() else {
        return;
    };
    RESTARTING.store(true, Ordering::SeqCst);
    let mut snapshot = view.snapshot(window, cx);
    snapshot.update_notes = Some(update.notes.clone());
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        let restore = state::save(&snapshot);
        let restore_file = restore.clone();
        let result = blocking(cx, move || -> anyhow::Result<String> {
            update.stage()?.install_and_relaunch(restore.as_deref())
        })
        .await;
        let error = match result {
            Some(Ok(_)) => {
                let _ = cx.update(|_, cx| cx.quit());
                return;
            }
            Some(Err(e)) => {
                update::log(&format!("更新失败：{e:#}"));
                e.to_string()
            }
            None => {
                update::log("更新线程异常退出");
                "更新线程异常退出".to_owned()
            }
        };
        if let Some(path) = restore_file {
            let _ = std::fs::remove_file(path);
        }
        RESTARTING.store(false, Ordering::SeqCst);
        let _ = this.update(cx, |view, cx| {
            view.update.install_failed(error);
            cx.notify();
        });
    })
    .detach();
}

/// 更新后的新窗口：提示"已更新到 x.y.z"，点击打开更新历史并定位到这一版；几秒后自动消失。
/// 更新历史里没有这一版时（不应出现），改为显示更新包附带的更新内容。
pub(super) fn notify_updated(notes: String, window: &mut Window, cx: &mut Context<MainView>) {
    cx.spawn_in(window, async move |_, cx| {
        cx.background_executor().timer(Duration::from_millis(500)).await;
        let _ = cx.update(|window, cx| {
            let title = format!("已更新到 {}", update::CURRENT_VERSION);
            let in_history = history::has_current_version();
            let mut note = Notification::success(if in_history || !notes.trim().is_empty() {
                "点击查看这一版的更新内容".to_owned()
            } else {
                "程序已更新并恢复了之前的界面".to_owned()
            })
            .title(title);
            if in_history {
                note = note.on_click(|_, window, cx| history::open(window, cx));
            } else if !notes.trim().is_empty() {
                note = note.on_click(move |_, window, cx| show_notes(notes.clone(), window, cx));
            }
            window.push_notification(note, cx);
        });
    })
    .detach();
}

fn show_notes(notes: String, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title(format!("{} 更新内容", update::CURRENT_VERSION))
            .w(px(560.))
            .child(notes_view("updated-notes", &notes, 320., cx))
            .footer(
                DialogFooter::new().child(
                    Button::new("close-notes")
                        .primary()
                        .label("关闭")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn available(version: &str) -> Available {
        Available::for_test(version)
    }

    #[test]
    fn found_update_only_shows_a_badge() {
        let mut status = Status::default();
        assert_eq!(status.badge(), None);
        status.offer(available("9.9.9"));
        assert_eq!(status.badge(), Some(Badge::Available("9.9.9".into())));
        // 后台反复检查只会刷新提醒，不会进入安装
        status.offer(available("9.9.9"));
        assert!(!status.is_installing());
    }

    #[test]
    fn later_hides_until_a_newer_version() {
        let mut status = Status::default();
        status.offer(available("9.9.9"));
        status.dismiss();
        assert_eq!(status.badge(), None);
        status.offer(available("9.9.9"));
        assert_eq!(status.badge(), None, "同一版本不再提醒");
        status.offer(available("9.9.10"));
        assert_eq!(status.badge(), Some(Badge::Available("9.9.10".into())));
    }

    fn manual(version: &str) -> Manual {
        Manual {
            version: version.into(),
            notes: String::new(),
            reason: "/usr/bin 是安装目录".into(),
        }
    }

    #[test]
    fn manual_update_shows_badge_but_never_installs() {
        let mut status = Status::default();
        status.offer_manual(manual("9.9.9"));
        assert_eq!(status.badge(), Some(Badge::Available("9.9.9".into())));
        assert!(status.begin_install().is_none(), "不能一键更新时不进入安装");
        assert!(matches!(status, Status::Manual { .. }));
        status.dismiss();
        assert_eq!(status.badge(), None);
        status.offer_manual(manual("9.9.9"));
        assert_eq!(status.badge(), None, "同一版本不再提醒");
        status.offer_manual(manual("9.9.10"));
        assert_eq!(status.badge(), Some(Badge::Available("9.9.10".into())));
    }

    #[test]
    fn install_starts_only_when_clicked_and_can_retry() {
        let mut status = Status::default();
        assert!(status.begin_install().is_none(), "没有新版本时不安装");
        status.offer(available("9.9.9"));
        let update = status.begin_install().unwrap();
        assert_eq!(update.version, "9.9.9");
        assert_eq!(status.badge(), Some(Badge::Installing));
        assert!(status.begin_install().is_none(), "安装中不能重复开始");
        status.offer(available("9.9.10"));
        assert!(status.is_installing(), "安装中忽略新的检查结果");

        status.install_failed("新版本没能启动".into());
        assert_eq!(status.badge(), Some(Badge::Failed));
        assert_eq!(status.begin_install().unwrap().version, "9.9.9");
        status.install_failed("again".into());
        status.dismiss();
        assert_eq!(status.badge(), None);
    }
}
