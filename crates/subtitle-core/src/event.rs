//! 跨格式的字幕抽象。
//!
//! [`Event`] 描述一条字幕应具备的能力，[`Document`] 描述一个字幕文件。
//! 时间轴变换、筛选等算法只依赖这两个 trait，对所有格式只实现一次。
//!
//! 操作按层构建，上层只通过下层完成工作：
//!
//! | 层 | 操作 | 说明 |
//! | --- | --- | --- |
//! | 0 | [`Timestamp::shift`]、[`Timestamp::rescale`] | 单个时间点的运算 |
//! | 1 | [`Event::retime`]、[`Event::shift`] | 单条字幕；所有时间操作（平移、帧率换算……）都经过 `Event::retime` |
//! | 2 | [`Document::select_mut`]、[`Document::retime`] | 选出字幕，再对每条应用第 1 层操作 |
//!
//! 例如"图层 1 的字幕提前 0.2 秒"：
//!
//! ```
//! # use subtitle_core::{AssDocument, Document, Event, Shift, TextFormat, filter};
//! # let src = "[Events]\nFormat: Layer, Start, End, Text\nDialogue: 1,0:00:01.00,0:00:02.00,x\n";
//! # let mut doc = AssDocument::parse(src, TextFormat::default()).unwrap();
//! doc.select_mut(&filter::layers([1])).for_each(|e| e.shift(Shift::from_millis(-200)));
//! # assert_eq!(doc.events().next().unwrap().start().as_millis(), 800);
//! ```

use crate::Timestamp;
use crate::encoding::TextFormat;
use crate::filter::Filter;
use crate::markup::RichText;
use crate::transform::{Shift, Transform};

/// 在 `slots` 指定的位置之间，按时间对元素稳定排序；供各格式实现 [`Document::sort_by_time`]。
pub(crate) fn sort_slots<T, E: Event>(items: &mut [T], slots: &[usize], event: impl Fn(&T) -> &E)
where
    T: Clone,
{
    let mut picked: Vec<T> = slots.iter().map(|&i| items[i].clone()).collect();
    picked.sort_by_key(|t| (event(t).start(), event(t).end()));
    for (&slot, item) in slots.iter().zip(picked) {
        items[slot] = item;
    }
}

pub trait Event {
    fn start(&self) -> Timestamp;
    fn end(&self) -> Timestamp;
    fn set_start(&mut self, t: Timestamp);
    fn set_end(&mut self, t: Timestamp);

    fn text(&self) -> RichText;
    fn set_text(&mut self, text: &RichText);

    /// 图层；不支持图层的格式返回 `None`。
    fn layer(&self) -> Option<i64> {
        None
    }

    /// 样式名；不支持样式的格式返回 `None`。
    fn style(&self) -> Option<&str> {
        None
    }

    /// 是否为注释（不显示的字幕）。
    fn is_comment(&self) -> bool {
        false
    }

    /// 说话人（ASS/SSA 的 Name 字段）；不支持的格式返回 `None`。
    fn actor(&self) -> Option<&str> {
        None
    }

    /// 特效（ASS/SSA 的 Effect 字段）；不支持的格式返回 `None`。
    fn effect(&self) -> Option<&str> {
        None
    }

    /// 按字段名读取原始值（ASS/SSA 按 Format 中的字段名，不区分大小写）；不支持的格式返回 `None`。
    fn field(&self, _name: &str) -> Option<&str> {
        None
    }

    // 以下 setter 返回是否成功：格式不支持该属性或值不合法时返回 false，且不做任何修改。

    fn set_layer(&mut self, _layer: i64) -> bool {
        false
    }

    fn set_style(&mut self, _style: &str) -> bool {
        false
    }

    fn set_actor(&mut self, _actor: &str) -> bool {
        false
    }

    fn set_effect(&mut self, _effect: &str) -> bool {
        false
    }

    /// 设为注释 / 取消注释。
    fn set_comment(&mut self, _comment: bool) -> bool {
        false
    }

    /// 按字段名写入原始值。
    fn set_field(&mut self, _name: &str, _value: &str) -> bool {
        false
    }

    fn duration(&self) -> i64 {
        self.end().as_millis() - self.start().as_millis()
    }

    /// 对开始、结束时间应用变换（平移、帧率换算或自定义变换）。
    fn retime(&mut self, transform: &dyn Transform) {
        self.set_start(transform.apply(self.start()));
        self.set_end(transform.apply(self.end()));
    }

    /// 整体平移，如 `shift(Shift::from_secs(1.5))`、`shift(Shift::from_millis(-80))`。
    /// 结果不早于 0。
    fn shift(&mut self, by: Shift) {
        self.retime(&by);
    }
}

pub trait Document {
    type Event: Event;

    fn events(&self) -> impl Iterator<Item = &Self::Event>;
    fn events_mut(&mut self) -> impl Iterator<Item = &mut Self::Event>;

    /// 序列化为文本（不含编码处理）。
    fn to_text(&self) -> String;
    fn text_format(&self) -> &TextFormat;

    // ---- 增 ----

    /// 按本文档的格式新建一条字幕（不插入文档），如 ASS 使用 `[Events]` 的 Format 与默认样式。
    fn new_event(&self, start: Timestamp, end: Timestamp, text: &RichText) -> Self::Event;

    /// 插入到第 `index` 条字幕之前；`index` 不小于条数时追加到最后一条字幕之后。
    /// 字幕以外的内容（ASS 的其他行、SRT 的杂行）保持原位。
    fn insert(&mut self, index: usize, event: Self::Event);

    /// 追加到最后一条字幕之后。
    fn push(&mut self, event: Self::Event) {
        let len = self.len();
        self.insert(len, event);
    }

    // ---- 删 ----

    /// 删除第 `index` 条字幕并返回；不存在时返回 `None`。
    fn remove(&mut self, index: usize) -> Option<Self::Event>;

    /// 删除符合 `filter` 的字幕，返回删除的条数。
    fn remove_where(&mut self, filter: &dyn Filter) -> usize;

    /// 删除全部字幕（保留文件头、样式等其他内容），返回删除的条数。
    fn clear(&mut self) -> usize {
        self.remove_where(&crate::filter::All)
    }

    // ---- 查 ----

    /// 字幕条数（ASS 的 Comment 也计入）。
    fn len(&self) -> usize {
        self.events().count()
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 第 `index` 条字幕（从 0 开始，按文件中的顺序，ASS 的 Comment 也计入）。
    fn event(&self, index: usize) -> Option<&Self::Event> {
        self.events().nth(index)
    }

    /// 第 `index` 条字幕（可修改）。
    fn event_mut(&mut self, index: usize) -> Option<&mut Self::Event> {
        self.events_mut().nth(index)
    }

    /// 第一条符合 `filter` 的字幕。
    fn find(&self, filter: &dyn Filter) -> Option<&Self::Event> {
        self.events().find(|e| filter.matches(*e))
    }

    /// 第一条符合 `filter` 的字幕（可修改）。
    fn find_mut(&mut self, filter: &dyn Filter) -> Option<&mut Self::Event> {
        self.events_mut().find(|e| filter.matches(&**e))
    }

    /// 第一条符合 `filter` 的字幕的序号。
    fn position(&self, filter: &dyn Filter) -> Option<usize> {
        self.events().position(|e| filter.matches(e))
    }

    /// 所有符合 `filter` 的字幕的序号，可配合 [`Document::remove`]、[`Document::insert`] 使用。
    fn positions(&self, filter: &dyn Filter) -> Vec<usize> {
        self.events()
            .enumerate()
            .filter(|(_, e)| filter.matches(*e))
            .map(|(i, _)| i)
            .collect()
    }

    /// 符合 `filter` 的字幕（只读）。
    fn select<'a>(&'a self, filter: &'a dyn Filter) -> impl Iterator<Item = &'a Self::Event> {
        self.events().filter(move |e| filter.matches(*e))
    }

    /// 符合 `filter` 的字幕，可对其逐条应用 [`Event`] 的操作。
    fn select_mut<'a>(&'a mut self, filter: &'a dyn Filter) -> impl Iterator<Item = &'a mut Self::Event> {
        self.events_mut().filter(move |e| filter.matches(&**e))
    }

    // ---- 改 ----

    /// 对符合 `filter` 的字幕应用 `transform`，返回调整的条数。
    fn retime(&mut self, transform: &dyn Transform, filter: &dyn Filter) -> usize {
        self.select_mut(filter).map(|e| e.retime(transform)).count()
    }

    /// 按开始时间（相同时按结束时间）稳定排序，字幕以外的内容保持原位。
    fn sort_by_time(&mut self);
}
