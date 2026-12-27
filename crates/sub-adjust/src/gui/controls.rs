//! 复选框与单选框。
//!
//! gpui-component 自带的版本把勾按指示框左上角 1px 绝对定位，在 125%、150% 这类非整数缩放下，
//! 勾会向左上偏约 1 像素（小尺寸的复选框尤其明显）。这里用 gpui-base 的无样式组件重新组合：
//! 键盘、焦点与无障碍行为仍由 gpui-base 负责，勾改为在指示框内用 flex 居中。
//! 外观（尺寸、颜色、圆角）与 gpui-component 保持一致。

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{self, CheckboxIndicator, CheckboxState};
use gpui_kit::component::{ActiveTheme as _, Size, ThemeStyled as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Axis, ElementId, FocusHandle, Hsla, Rems, SharedString, Window, div, px, relative, rems, svg,
};

type ClickHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type SelectHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type IndexHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// 指示框边长与旁边文字的字号（rem），沿用 gpui-component 的尺寸阶梯。
fn metrics(size: Size) -> (f32, f32) {
    match size {
        Size::XSmall => (0.75, 0.75),
        Size::Small => (0.875, 0.875),
        Size::Large => (1.125, 1.),
        _ => (1., 0.875),
    }
}

/// 勾的边长：约为指示框的 2/3，与 gpui-component 相同。
fn mark_size(size: Size) -> f32 {
    match size {
        Size::XSmall => 0.5,
        Size::Small => 0.625,
        Size::Large => 0.875,
        _ => 0.75,
    }
}

/// 居中的勾（或半选的横线）。
fn mark(icon: IconName, size: Size, color: Hsla) -> impl IntoElement {
    svg()
        .flex_none()
        .size(rems(mark_size(size)))
        .path(icon.path())
        .text_color(color)
}

/// 指示框与标签排成一行；有标签时让指示框对齐标签首行的中线。
fn row(size: Size, has_label: bool) -> (Rems, Rems) {
    let (indicator, text) = metrics(size);
    let offset = if has_label {
        ((text * 1.25 - indicator) * 0.5).max(0.)
    } else {
        0.
    };
    (rems(indicator), rems(offset))
}

fn label_text(label: SharedString, size: Size, cx: &App) -> impl IntoElement {
    div()
        .line_height(relative(1.25))
        .map(|d| match size {
            Size::XSmall => d.text_xs(),
            Size::Large => d.text_base(),
            _ => d.text_sm(),
        })
        .text_color(cx.theme().foreground)
        .child(label)
}

fn focus_visible(id: &ElementId, window: &mut Window, cx: &mut App) -> (FocusHandle, bool) {
    let handle = window
        .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let visible = handle.is_focused(window) && window.last_input_was_keyboard();
    (handle, visible)
}

#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    state: CheckboxState,
    size: Size,
    on_click: Option<ClickHandler>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
            accessibility_label: None,
            state: CheckboxState::Unchecked,
            size: Size::Medium,
            on_click: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// 没有可见标签时供读屏软件与 driver 使用的名称。
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        if self.state != CheckboxState::Indeterminate {
            self.state = if checked {
                CheckboxState::Checked
            } else {
                CheckboxState::Unchecked
            };
        }
        self
    }

    /// 半选（显示横线），优先于 [`checked`](Self::checked)。
    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        if indeterminate {
            self.state = CheckboxState::Indeterminate;
        }
        self
    }

    pub fn xsmall(mut self) -> Self {
        self.size = Size::XSmall;
        self
    }

    pub fn small(mut self) -> Self {
        self.size = Size::Small;
        self
    }

    /// 点击后的勾选状态（半选点击后为勾选）。
    pub fn on_click(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (indicator, offset) = row(self.size, self.label.is_some());
        let (focus, focus_visible) = focus_visible(&self.id, window, cx);
        let theme = cx.theme();
        let filled = self.state != CheckboxState::Unchecked;
        let (primary, on_primary) = (theme.tokens.primary, theme.primary_foreground);
        let accessibility_label = self.accessibility_label.or_else(|| self.label.clone());
        let on_click = self.on_click;

        base::Checkbox::new(self.id)
            .state(self.state)
            .track_focus(&focus)
            .when_some(accessibility_label, |this, label| this.accessibility_label(label))
            .when_some(on_click, |this, on_click| {
                this.on_change(move |next, _, window, cx| {
                    window.prevent_default();
                    on_click(&(next == CheckboxState::Checked), window, cx);
                })
            })
            .flex()
            .gap_2()
            .items_start()
            .rounded(theme.radius * 0.5)
            .when(focus_visible, |this| this.focus_ring_style(window, cx))
            .child(
                CheckboxIndicator::new()
                    .state(self.state)
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(indicator)
                    .mt(offset)
                    .border_1()
                    .rounded(theme.radius.min(px(4.)))
                    .map(|this| {
                        if filled {
                            this.border_color(primary).bg(primary)
                        } else {
                            this.border_color(theme.muted_foreground).bg(theme.input_background())
                        }
                    })
                    .map(|this| match self.state {
                        CheckboxState::Checked => this.child(mark(IconName::Check, self.size, on_primary)),
                        CheckboxState::Indeterminate => this.child(mark(IconName::Minus, self.size, on_primary)),
                        CheckboxState::Unchecked => this,
                    }),
            )
            .when_some(self.label, |this, label| this.child(label_text(label, self.size, cx)))
    }
}

/// 单选项，只能放在 [`RadioGroup`] 中。
pub struct Radio {
    id: ElementId,
    label: Option<SharedString>,
}

impl Radio {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    fn render(
        self,
        (ix, total): (usize, usize),
        checked: bool,
        on_select: Option<SelectHandler>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let size = Size::Medium;
        let (indicator, offset) = row(size, self.label.is_some());
        let (focus, focus_visible) = focus_visible(&self.id, window, cx);
        let theme = cx.theme();
        let (primary, on_primary) = (theme.tokens.primary, theme.primary_foreground);

        base::Radio::new(self.id)
            .checked(checked)
            .set_position(ix + 1, total)
            .track_focus(&focus)
            .when_some(self.label.clone(), |this, label| this.accessibility_label(label))
            .when_some(on_select, |this, on_select| {
                this.on_change(move |_, _, window, cx| {
                    window.prevent_default();
                    on_select(window, cx);
                })
            })
            .flex()
            .gap_2()
            .items_start()
            .rounded(theme.radius * 0.5)
            .when(focus_visible, |this| this.focus_ring_style(window, cx))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(indicator)
                    .mt(offset)
                    .border_1()
                    .rounded_full_style(cx)
                    .map(|this| {
                        if checked {
                            this.border_color(primary)
                                .bg(primary)
                                .child(mark(IconName::Check, size, on_primary))
                        } else {
                            this.border_color(theme.muted_foreground).bg(theme.input_background())
                        }
                    }),
            )
            .when_some(self.label, |this, label| this.child(label_text(label, size, cx)))
            .into_any_element()
    }
}

/// 一组互斥的单选框；方向键在组内切换，整组只占一个 Tab 位置（由 gpui-base 处理）。
#[derive(IntoElement)]
pub struct RadioGroup {
    id: ElementId,
    axis: Axis,
    radios: Vec<Radio>,
    selected: Option<usize>,
    on_change: Option<IndexHandler>,
}

impl RadioGroup {
    pub fn horizontal(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            axis: Axis::Horizontal,
            radios: Vec::new(),
            selected: None,
            on_change: None,
        }
    }

    pub fn child(mut self, radio: Radio) -> Self {
        self.radios.push(radio);
        self
    }

    pub fn selected_index(mut self, index: Option<usize>) -> Self {
        self.selected = index;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for RadioGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let total = self.radios.len();
        let radios: Vec<AnyElement> = self
            .radios
            .into_iter()
            .enumerate()
            .map(|(ix, radio)| {
                let on_select = self.on_change.clone().map(|on_change| {
                    Rc::new(move |window: &mut Window, cx: &mut App| on_change(&ix, window, cx)) as SelectHandler
                });
                radio.render((ix, total), self.selected == Some(ix), on_select, window, cx)
            })
            .collect();
        base::RadioGroup::new(self.id)
            .axis(self.axis)
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_3()
            .children(radios)
    }
}
