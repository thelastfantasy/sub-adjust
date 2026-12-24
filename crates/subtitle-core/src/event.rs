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

    /// 第 `index` 条字幕（从 0 开始，按文件中的顺序，ASS 的 Comment 也计入）。
    fn event_mut(&mut self, index: usize) -> Option<&mut Self::Event> {
        self.events_mut().nth(index)
    }

    /// 符合 `filter` 的字幕（只读）。
    fn select<'a>(&'a self, filter: &'a dyn Filter) -> impl Iterator<Item = &'a Self::Event> {
        self.events().filter(move |e| filter.matches(*e))
    }

    /// 符合 `filter` 的字幕，可对其逐条应用 [`Event`] 的操作。
    fn select_mut<'a>(&'a mut self, filter: &'a dyn Filter) -> impl Iterator<Item = &'a mut Self::Event> {
        self.events_mut().filter(move |e| filter.matches(&**e))
    }

    /// 对符合 `filter` 的字幕应用 `transform`，返回调整的条数。
    fn retime(&mut self, transform: &dyn Transform, filter: &dyn Filter) -> usize {
        self.select_mut(filter).map(|e| e.retime(transform)).count()
    }
}
