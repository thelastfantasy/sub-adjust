//! 图形界面：左侧导航，右侧为三个功能页。
//!
//! 每个页面由 [`page`] 组织为"标题 → 分组内容 → 底部操作栏"。

mod adjust;
mod controls;
mod convert;
#[cfg(target_os = "linux")]
mod fonts;
mod fps;
mod graphics;
mod help;
mod history;
mod picker;
mod selection;
mod state;
mod updater;
mod version_footer;
pub(crate) mod workdir;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use controls::Checkbox;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarMode};
use gpui_kit::component::sidebar::{Sidebar, SidebarFooter, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, Theme, TitleBar, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyView, App, Bounds, ClickEvent, Context, Decorations, Div, Entity, ExternalPaths, PathPromptOptions,
    SharedString, Window, WindowBounds, WindowOptions, div, point, px, size,
};
use subtitle_core::Format;

use crate::jobs::{self, Report};
use crate::update;
use selection::{Check, FileSelection, Row};

const ISSUES_URL: &str = "https://github.com/thelastfantasy/sub-adjust/issues";
const WINDOW_TITLE: &str = concat!("sub-adjust v", env!("CARGO_PKG_VERSION"));

// 默认的 `Assets` 只含组件自带的图标，这里额外嵌入界面用到的几个 Lucide 图标
gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Captions,
        TimerReset,
        ArrowRightLeft,
        Gauge,
        Files,
        RotateCcw,
        SquareTerminal,
        Folder,
        ChevronRight,
        ChevronDown,
        CircleQuestionMark
    ]
);

struct AppAssets;

impl gpui_kit::AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

pub fn run() {
    let saved_env = graphics::apply_env();
    gpui_kit::application().with_assets(AppAssets).run(move |cx| {
        // 内置字体要在 init 之前注册：init 解析等宽字体时，系统没有任何字体会 panic
        #[cfg(target_os = "linux")]
        let system_fonts = fonts::install_fallback(cx);
        gpui_kit::init(cx);
        #[cfg(target_os = "linux")]
        fonts::apply_theme_fallback(&system_fonts, cx);
        // 内容可滚动时始终显示（细）滚动条，而不是只在滚动时短暂出现
        Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
        // 自动更新重启后，新窗口出现在原来的位置、保持原来的大小
        let restored = state::take();
        let window_bounds = match restored.as_ref().and_then(|s| s.window) {
            Some(w) => {
                let bounds = Bounds::new(point(px(w.x), px(w.y)), size(px(w.width), px(w.height)));
                if w.maximized {
                    WindowBounds::Maximized(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }
            }
            None => WindowBounds::Windowed(Bounds::centered(None, size(px(880.), px(640.)), cx)),
        };
        let options = WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(px(720.), px(560.))),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: Some(WINDOW_TITLE.into()),
                ..Default::default()
            }),
            // 与 sub-adjust.desktop 的文件名、StartupWMClass 一致，桌面环境据此显示图标和名称
            app_id: Some("sub-adjust".into()),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            // 窗口（及其渲染器）已创建，不再需要强制 OpenGL 的环境变量
            graphics::restore_env(saved_env);
            cx.new(|cx| MainView::new(restored, window, cx))
        });
        cx.spawn(async move |_| {
            // 没有可用的显卡驱动、连不上显示服务器等：给出提示并以非零状态退出，而不是留下一个没有窗口的进程
            if let Err(e) = opened.await {
                log::error!("无法打开窗口：{e:#}");
                graphics::report_failure(&format!("{e:#}"));
                std::process::exit(1);
            }
        })
        .detach();
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Adjust,
    Convert,
    Fps,
}

impl Page {
    const ALL: [Page; 3] = [Page::Adjust, Page::Convert, Page::Fps];

    fn label(self) -> &'static str {
        match self {
            Page::Adjust => "时间轴调整",
            Page::Convert => "SRT 转 ASS",
            Page::Fps => "帧率转换",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Page::Adjust => IconName::TimerReset,
            Page::Convert => IconName::ArrowRightLeft,
            Page::Fps => IconName::Gauge,
        }
    }
}

struct MainView {
    page: Page,
    adjust: Entity<adjust::AdjustPage>,
    convert: Entity<convert::ConvertPage>,
    fps: Entity<fps::FpsPage>,
    update: updater::Status,
    /// "检查更新"（更新历史对话框中）的进行状态与结果。
    check: updater::Check,
    /// Linux 上系统缺少中文字体时的提示（见 [`fonts`]）。
    font_prompt: Option<AnyView>,
}

impl MainView {
    /// `restored` 为自动更新重启前保存的界面状态：恢复页面、目录、勾选与输入内容。
    fn new(restored: Option<state::Snapshot>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = workdir::initial_dir();
        let dir_or_initial = |dir: Option<&PathBuf>| dir.filter(|d| d.is_dir()).cloned().unwrap_or(initial.clone());
        let adjust_dir = dir_or_initial(restored.as_ref().map(|s| &s.adjust.dir));
        let convert_dir = dir_or_initial(restored.as_ref().map(|s| &s.convert.dir));
        let mut view = Self {
            page: Page::Adjust,
            adjust: cx.new(|cx| adjust::AdjustPage::new(adjust_dir, window, cx)),
            convert: cx.new(|cx| convert::ConvertPage::new(convert_dir, window, cx)),
            fps: cx.new(|cx| fps::FpsPage::new(window, cx)),
            update: updater::Status::default(),
            check: updater::Check::default(),
            #[cfg(target_os = "linux")]
            font_prompt: fonts::FontPrompt::new_if_needed(cx).map(Into::into),
            #[cfg(not(target_os = "linux"))]
            font_prompt: None,
        };
        if let Some(s) = restored {
            view.page = Page::ALL.get(s.page).copied().unwrap_or(Page::Adjust);
            view.adjust.update(cx, |page, cx| page.restore(&s.adjust, window, cx));
            view.convert.update(cx, |page, cx| page.restore(&s.convert, window, cx));
            view.fps.update(cx, |page, cx| page.restore(&s.fps, window, cx));
            if let Some(notes) = s.update_notes {
                updater::notify_updated(notes, window, cx);
            }
        }
        updater::start(window, cx);
        update::report_started();
        check_renderer(window, cx);
        view
    }

    fn busy(&self, cx: &App) -> bool {
        self.adjust.read(cx).is_running() || self.convert.read(cx).is_running() || self.fps.read(cx).is_running()
    }

    fn snapshot(&self, window: &Window, cx: &App) -> state::Snapshot {
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(b) => (b, false),
            WindowBounds::Maximized(b) => (b, true),
            WindowBounds::Fullscreen(b) => (b, false),
        };
        state::Snapshot {
            window: Some(state::WindowState {
                x: bounds.origin.x.into(),
                y: bounds.origin.y.into(),
                width: bounds.size.width.into(),
                height: bounds.size.height.into(),
                maximized,
            }),
            page: Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0),
            adjust: self.adjust.read(cx).snapshot(cx),
            convert: self.convert.read(cx).snapshot(cx),
            fps: self.fps.read(cx).snapshot(cx),
            update_notes: None,
        }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items = Page::ALL.map(|page| {
            SidebarMenuItem::new(page.label())
                .icon(Icon::new(page.icon()))
                .active(self.page == page)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    cx.notify();
                }))
        });

        Sidebar::new("nav")
            .collapsible(false)
            .w(px(200.))
            .header(
                SidebarHeader::new().child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .size_8()
                                .flex_none()
                                .rounded_md()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(cx.theme().primary)
                                .text_color(cx.theme().primary_foreground)
                                .child(Icon::new(IconName::Captions)),
                        )
                        .child(
                            v_flex()
                                .child(div().text_sm().font_semibold().child("字幕工具箱"))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("sub-adjust"),
                                ),
                        ),
                ),
            )
            .child(SidebarGroup::new("功能").child(SidebarMenu::new().children(items)))
            .footer(
                SidebarFooter::new().child(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .children(self.font_prompt.clone())
                        .child(version_footer::footer(updater::notice(self, cx), cx.entity(), cx)),
                ),
            )
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.page {
            Page::Adjust => self.adjust.clone().into_any_element(),
            Page::Convert => self.convert.clone().into_any_element(),
            Page::Fps => self.fps.clone().into_any_element(),
        };
        // 系统不画标题栏时（GNOME Wayland 等客户端装饰）自己画：可拖动、双击最大化、带窗口按钮；
        // X11 与支持服务端装饰的桌面由系统画，这里不重复
        let client_decorated = matches!(window.window_decorations(), Decorations::Client { .. });

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .when(client_decorated, |this| {
                this.child(TitleBar::new().child(div().text_sm().child(WINDOW_TITLE)))
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(cx))
                    .child(div().flex_1().min_w_0().h_full().child(content)),
            )
    }
}

/// 用的是显示全黑的旧版软件 Vulkan 时，以 OpenGL 模式重新启动（见 [`graphics`]）。
fn check_renderer(window: &Window, cx: &mut App) {
    let Some(specs) = window.gpu_specs() else { return };
    log::info!("显卡：{specs:?}");
    if graphics::Renderer::from_env() == graphics::Renderer::Auto
        && graphics::is_broken_software_vulkan(specs.is_software_emulated, &specs.driver_name, &specs.driver_info)
    {
        log::warn!("旧版 lavapipe（{}）显示不正常，改用 OpenGL 重新启动", specs.driver_info);
        if graphics::relaunch_with_gl() {
            cx.defer(|cx| cx.quit());
        }
    }
}

/// 页面骨架：标题与说明、可滚动的内容区、底部操作栏（左侧说明 + 右侧主按钮）。
fn page(
    title: &'static str,
    description: &'static str,
    body: impl IntoElement,
    summary: impl IntoElement,
    action: impl IntoElement,
    cx: &App,
) -> Div {
    v_flex()
        .size_full()
        .child(
            v_flex()
                .px_6()
                .pt_5()
                .pb_3()
                .gap_1()
                .child(div().text_xl().font_semibold().child(title))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(description),
                ),
        )
        .child(
            div()
                .id("page-body")
                .flex_1()
                .min_h_0()
                .child(v_flex().px_6().pb_4().gap_4().child(body))
                .overflow_y_scrollbar(),
        )
        .child(
            h_flex()
                .px_6()
                .py_3()
                .gap_4()
                .justify_between()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(summary),
                )
                .child(action),
        )
}

/// 接受从系统拖入的文件 / 文件夹：拖到上方时高亮，松开后交给 `on_drop` 处理。
fn accept_drop<V: 'static>(
    el: Div,
    cx: &mut Context<V>,
    on_drop: impl Fn(&mut V, &[PathBuf], &mut Context<V>) + 'static,
) -> Div {
    el.drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().drop_target))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| on_drop(this, paths.paths(), cx)))
}

/// 拖入路径对应的工作目录：拖入文件夹即该文件夹，拖入文件则为其所在的文件夹。
fn dropped_dir(paths: &[PathBuf]) -> Option<PathBuf> {
    let first = paths.first()?;
    if first.is_dir() {
        Some(first.clone())
    } else {
        first.parent().map(Path::to_path_buf)
    }
}

/// 拖入路径中的字幕文件：文件按扩展名筛选，文件夹取其中的字幕（不含子目录，避免一次加入过多文件）。
fn dropped_subtitles(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .flat_map(|p| {
            if p.is_dir() {
                jobs::scan_dir(p, jobs::ALL_FORMATS).unwrap_or_default()
            } else if Format::from_path(p).is_some() {
                vec![p.clone()]
            } else {
                Vec::new()
            }
        })
        .collect()
}

/// 带标题的分组。
fn section(title: &'static str) -> GroupBox {
    GroupBox::new()
        .fill()
        .title(div().text_sm().font_semibold().child(title))
}

/// 表单行：左侧固定宽度的标签，右侧控件。
fn field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    h_flex()
        .gap_3()
        .child(div().w(px(96.)).flex_none().text_sm().child(label))
        .child(div().flex_1().min_w_0().child(control))
}

/// 带说明按钮的表单行：标签旁边放一个问号，控件可以比一行高（标签与控件首行对齐）。
fn field_help(label: &'static str, help: &'static help::Help, control: impl IntoElement) -> impl IntoElement {
    h_flex()
        .gap_3()
        .items_start()
        .child(
            h_flex()
                .w(px(96.))
                .h_8()
                .flex_none()
                .gap_0p5()
                .text_sm()
                .child(label)
                .child(help::help_button(label, help)),
        )
        .child(div().flex_1().min_w_0().child(control))
}

/// 主操作按钮，执行中显示加载状态。
fn action_button(id: &'static str, label: &'static str, running: bool) -> Button {
    use gpui_kit::component::Disableable as _;
    Button::new(id)
        .primary()
        .icon(Icon::new(IconName::Play))
        .label(if running { "处理中…" } else { label })
        .loading(running)
        .disabled(running)
}

fn format_tag(path: &Path) -> Tag {
    match Format::from_path(path) {
        Some(Format::Srt) => Tag::info().child("SRT"),
        Some(Format::Ass) => Tag::success().child("ASS"),
        Some(Format::Ssa) => Tag::warning().child("SSA"),
        None => Tag::secondary().child("?"),
    }
}

/// 文件列表中的一行：文件，以及可选的说明（如失败原因）。
struct FileRow {
    path: PathBuf,
    /// 显示的名称：位于 `root` 下时为相对路径（如 `SP/SP01.srt`），否则为文件名。
    label: SharedString,
    detail: Option<SharedString>,
}

impl FileRow {
    fn new(path: &Path, root: Option<&Path>) -> Self {
        let label = root.and_then(|r| path.strip_prefix(r).ok()).map_or_else(
            || jobs::display_name(path),
            |rel| rel.to_string_lossy().replace('\\', "/"),
        );
        Self {
            path: path.to_path_buf(),
            label: label.into(),
            detail: None,
        }
    }
}

/// 超过这么多行时列表切换为紧凑样式（行距、字号、标签都收窄）。
const COMPACT_ROWS: usize = 8;

/// 文件列表：带边框的列表框，每行为格式标签 + 文件名（+ 说明），内容多时可滚动。
fn file_list(id: &'static str, files: &[PathBuf], root: Option<&Path>, cx: &App) -> AnyElement {
    file_rows(id, files.iter().map(|f| FileRow::new(f, root)).collect(), "", 190., cx)
}

fn file_rows(id: &'static str, rows: Vec<FileRow>, empty: &'static str, max_h: f32, cx: &App) -> AnyElement {
    if rows.is_empty() {
        return empty_hint(empty, cx);
    }
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    let compact = rows.len() > COMPACT_ROWS;
    div()
        .id(id)
        .max_h(px(max_h))
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(cx.theme().background)
        .child(v_flex().children(rows.into_iter().enumerate().map(move |(i, row)| {
            v_flex()
                .px_3()
                .map(|d| if compact { d.py_0p5() } else { d.py_1p5() })
                .gap_0p5()
                .when(i > 0, |d| d.border_t_1().border_color(border))
                .child(
                    h_flex()
                        .gap_2()
                        .child(format_tag(&row.path).xsmall())
                        .child(name_text(row.label, compact)),
                )
                .when_some(row.detail, |d, detail| {
                    d.child(div().text_xs().text_color(muted).whitespace_normal().child(detail))
                })
        })))
        .overflow_y_scrollbar()
        .into_any_element()
}

/// 操作说明中"已排除"的部分，没有排除时为空。
fn excluded_note(excluded: usize) -> String {
    if excluded == 0 {
        String::new()
    } else {
        format!("（未勾选 {excluded} 个）")
    }
}

/// 列表为空时的提示。
fn empty_hint(text: &'static str, cx: &App) -> AnyElement {
    h_flex()
        .py_4()
        .justify_center()
        .gap_2()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(IconName::Info).small())
        .child(text)
        .into_any_element()
}

/// 文件名：占满剩余宽度，过长时截断；紧凑模式用小一号的字。
fn name_text(name: impl Into<SharedString>, compact: bool) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .map(|d| if compact { d.text_xs() } else { d.text_sm() })
        .child(name.into())
}

/// 可勾选的文件列表：顶部为全选与计数，树形模式下文件夹可展开 / 折叠，
/// 勾选文件夹即勾选其下所有文件。`get` 取出页面中的勾选状态。
fn selection_list<V: 'static>(
    id: &'static str,
    sel: &FileSelection,
    empty: &'static str,
    cx: &mut Context<V>,
    get: fn(&mut V) -> &mut FileSelection,
) -> AnyElement {
    if sel.is_empty() {
        return empty_hint(empty, cx);
    }
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    let rows = sel.rows();
    let compact = rows.len() > COMPACT_ROWS;
    let eid = |kind: &str, i: usize| SharedString::from(format!("{id}-{kind}-{i}"));
    let indent = |depth: usize| px(12. + depth as f32 * 20.);
    let sized = |cb: Checkbox| if compact { cb.xsmall() } else { cb.small() };

    let all = sel.check();
    let header = h_flex()
        .px_3()
        .py_1()
        .gap_2()
        .justify_between()
        .border_b_1()
        .border_color(border)
        .child(
            sized(Checkbox::new(eid("all", 0)))
                .label("全选")
                .checked(all == Check::All)
                .indeterminate(all == Check::Partial)
                .on_click(cx.listener(move |this, _, _, cx| {
                    get(this).set_all(all != Check::All);
                    cx.notify();
                })),
        )
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child(format!("已选 {} / {}", sel.selected_count(), sel.len())),
        );

    let rows = rows.into_iter().enumerate().map(|(i, row)| {
        let line = h_flex()
            .pr_3()
            .map(|d| if compact { d.py_0p5() } else { d.py_1() })
            .gap_2()
            .when(i > 0, |d| d.border_t_1().border_color(border));
        match row {
            Row::Dir {
                path,
                name,
                depth,
                check,
                files,
                expanded,
            } => {
                let (toggle_path, expand_path, label_path) = (path.clone(), path.clone(), path);
                line.pl(indent(depth))
                    .child(
                        sized(Checkbox::new(eid("dir", i)))
                            .accessibility_label(name.clone())
                            .checked(check == Check::All)
                            .indeterminate(check == Check::Partial)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                get(this).toggle_dir(&toggle_path);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(eid("expand", i))
                            .accessibility_label(format!("{} {name}", if expanded { "折叠" } else { "展开" }))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                get(this).toggle_expanded(&expand_path);
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex()
                            .id(eid("dir-label", i))
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                get(this).toggle_expanded(&label_path);
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Folder).small().text_color(muted))
                            .child(name_text(name, compact))
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("{files} 个文件")),
                            ),
                    )
                    .into_any_element()
            }
            Row::File {
                path,
                name,
                depth,
                checked,
            } => {
                let (cb_path, label_path) = (path.clone(), path.clone());
                line.pl(indent(depth))
                    .child(
                        sized(Checkbox::new(eid("file", i)))
                            .accessibility_label(name.clone())
                            .checked(checked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                get(this).toggle_file(&cb_path);
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex()
                            .id(eid("file-label", i))
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                get(this).toggle_file(&label_path);
                                cx.notify();
                            }))
                            .child(format_tag(&path).xsmall())
                            .child(name_text(name, compact).when(!checked, |d| d.text_color(muted))),
                    )
                    .into_any_element()
            }
        }
    });

    v_flex()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(cx.theme().background)
        .child(header)
        .child(
            div()
                .id(id)
                .max_h(px(230.))
                .child(v_flex().children(rows))
                .overflow_y_scrollbar(),
        )
        .into_any_element()
}

/// 目录分组：路径 + 更改/刷新按钮 + 文件列表。
fn dir_section(
    id: &'static str,
    dir: &Path,
    list: AnyElement,
    on_change: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_refresh: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    section("工作目录").child(
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(Icon::new(IconName::FolderOpen).text_color(cx.theme().muted_foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .child(SharedString::from(dir.display().to_string())),
                    )
                    .child(
                        Button::new((id, 0usize))
                            .small()
                            .outline()
                            .label("更改")
                            .on_click(on_change),
                    )
                    .child(
                        Button::new((id, 1usize))
                            .small()
                            .ghost()
                            .icon(Icon::new(IconName::RefreshCw))
                            .tooltip("重新扫描")
                            .on_click(on_refresh),
                    ),
            )
            .child(list),
    )
}

/// 弹出目录选择框，选中后回调。
fn pick_dir<V: 'static>(cx: &mut Context<V>, on_pick: impl FnOnce(&mut V, PathBuf, &mut Context<V>) + 'static) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("选择字幕所在目录".into()),
    });
    cx.spawn(async move |this, cx| {
        if let Ok(Ok(Some(mut paths))) = rx.await
            && let Some(dir) = paths.pop()
        {
            workdir::save_last_dir(&dir);
            let _ = this.update(cx, |this, cx| on_pick(this, dir, cx));
        }
    })
    .detach();
}

/// 处理完成后展示结果。
///
/// `list_outputs` 为真（生成了新文件的操作）时总是弹窗列出输出文件，并提供"在文件夹中显示"；
/// 否则全部成功时只弹出通知，有失败或注意事项时才弹窗。
fn show_report(report: &Report, list_outputs: bool, root: Option<PathBuf>, window: &mut Window, cx: &mut App) {
    let outputs: Vec<PathBuf> = if list_outputs {
        report.outputs().cloned().collect()
    } else {
        Vec::new()
    };
    if outputs.is_empty() && !report.has_details() {
        window.push_notification(Notification::success(report.headline()).title("处理完成"), cx);
        return;
    }

    let title = if report.failed.is_empty() {
        "处理完成"
    } else {
        "部分文件处理失败"
    };
    let headline: SharedString = report.headline().into();
    let failed: Vec<(PathBuf, SharedString)> = report
        .failed
        .iter()
        .map(|(p, reason)| (p.clone(), reason.clone().into()))
        .collect();
    let notes = report.notes.clone();

    window.open_dialog(cx, move |dialog, _, cx| {
        let heading = |text: &'static str| div().text_sm().font_semibold().child(text);
        let mut body = v_flex().gap_3().child(div().text_sm().child(headline.clone()));
        if !outputs.is_empty() {
            body = body
                .child(heading("输出文件"))
                .child(file_list("report-outputs", &outputs, root.as_deref(), cx));
        }
        if !failed.is_empty() {
            let rows = failed
                .iter()
                .map(|(path, reason)| FileRow {
                    detail: Some(reason.clone()),
                    ..FileRow::new(path, root.as_deref())
                })
                .collect();
            body = body
                .child(heading("失败"))
                .child(file_rows("report-failed", rows, "", 180., cx));
        }
        for (i, note) in notes.iter().enumerate() {
            body = body
                .child(heading("注意"))
                .child(
                    div()
                        .text_sm()
                        .child(TextView::markdown(("report-note", i), note.message.clone())),
                )
                .child(file_rows(
                    "report-note-files",
                    note.files.iter().map(|f| FileRow::new(f, root.as_deref())).collect(),
                    "",
                    120.,
                    cx,
                ));
        }

        let reveal = outputs.first().cloned().map(|first| {
            Button::new("reveal")
                .outline()
                .icon(Icon::new(IconName::FolderOpen))
                .label("在文件夹中显示")
                .on_click(move |_, _, cx| cx.reveal_path(&first))
        });
        dialog
            .title(title)
            .w(px(560.))
            .child(div().id("report").max_h(px(440.)).child(body).overflow_y_scrollbar())
            .footer(
                DialogFooter::new()
                    .gap_2()
                    .children(reveal)
                    .child(DialogClose::new().child(Button::new("close-report").primary().label("关闭"))),
            )
    });
}

/// 弹窗显示命令行帮助（与终端中 `--help` 的内容一致）。
fn show_cli_help(window: &mut Window, cx: &mut App) {
    let help: SharedString = crate::cli::help_text().into();
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog.title("命令行帮助").w(px(640.)).child(
            div()
                .id("cli-help")
                .max_h(px(420.))
                .p_3()
                .rounded_md()
                .bg(cx.theme().muted)
                .font_family(cx.theme().mono_font_family.clone())
                .text_xs()
                .whitespace_normal()
                .child(help.clone())
                .overflow_y_scrollbar(),
        )
    });
}

fn notify_error(message: &str, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(message.to_owned()), cx);
}

/// 自动更新正在替换文件、即将重启；此时不再开始新的任务。
static RESTARTING: AtomicBool = AtomicBool::new(false);

/// 即将因自动更新而重启时提示并返回 `true`，调用方不应再开始任务。
fn restarting(window: &mut Window, cx: &mut App) -> bool {
    let restarting = RESTARTING.load(Ordering::SeqCst);
    if restarting {
        notify_error("正在安装更新，程序即将自动重启，请稍候", window, cx);
    }
    restarting
}

fn set_input(input: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut App) {
    let value = value.to_owned();
    input.update(cx, |state, cx| state.set_value(value, window, cx));
}

/// 在独立线程中执行阻塞操作（网络、文件替换），不占用界面与后台任务线程。
async fn blocking<T: Send + 'static>(
    cx: &gpui_kit::AsyncWindowContext,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    loop {
        match rx.try_recv() {
            Ok(value) => return Some(value),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                cx.background_executor().timer(Duration::from_millis(300)).await;
            }
        }
    }
}

/// 在后台线程执行 `job`，完成后回到 UI 线程调用 `done`。
fn run_in_background<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    list_outputs: bool,
    root: Option<PathBuf>,
    job: impl FnOnce() -> Report + Send + 'static,
    done: impl FnOnce(&mut V, &mut Window, &mut Context<V>) + 'static,
) {
    let task = cx.background_executor().spawn(async move { job() });
    cx.spawn_in(window, async move |this, cx| {
        let report = task.await;
        let _ = this.update_in(cx, |this, window, cx| {
            show_report(&report, list_outputs, root, window, cx);
            done(this, window, cx);
            cx.notify();
        });
    })
    .detach();
}

fn scan(dir: &Path, formats: &[Format]) -> Vec<PathBuf> {
    jobs::scan_tree(dir, formats).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_paths() {
        let dir = std::env::temp_dir().join(format!("sub-adjust-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["a.ass", "b.srt", "notes.txt", "sub/c.ssa"] {
            std::fs::write(dir.join(name), "").unwrap();
        }

        assert_eq!(dropped_dir(std::slice::from_ref(&dir)), Some(dir.clone()));
        assert_eq!(dropped_dir(&[dir.join("a.ass")]), Some(dir.clone()));
        assert_eq!(dropped_dir(&[]), None);

        // 文件夹只取当前层的字幕；单独拖入的文件按扩展名筛选
        let got = dropped_subtitles(&[dir.clone(), dir.join("notes.txt"), dir.join("sub/c.ssa")]);
        assert_eq!(got, [dir.join("a.ass"), dir.join("b.srt"), dir.join("sub/c.ssa")]);

        std::fs::remove_dir_all(dir).unwrap();
    }
}
