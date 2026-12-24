//! 跨格式的字幕抽象。
//!
//! [`Event`] 描述一条字幕应具备的能力，[`Document`] 描述一个字幕文件。
//! 时间轴变换、筛选等算法只依赖这两个 trait，对所有格式只实现一次。

use crate::Timestamp;
use crate::encoding::TextFormat;
use crate::filter::Filter;
use crate::markup::RichText;
use crate::transform::Transform;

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
}

pub trait Document {
    type Event: Event;

    fn events(&self) -> impl Iterator<Item = &Self::Event>;
    fn events_mut(&mut self) -> impl Iterator<Item = &mut Self::Event>;

    /// 序列化为文本（不含编码处理）。
    fn to_text(&self) -> String;
    fn text_format(&self) -> &TextFormat;

    /// 对符合 `filter` 的字幕的开始、结束时间应用 `transform`，返回调整的条数。
    fn retime(&mut self, transform: &(impl Transform + ?Sized), filter: &(impl Filter + ?Sized)) -> usize {
        let mut count = 0;
        for event in self.events_mut() {
            if filter.matches(&*event) {
                let (start, end) = (event.start(), event.end());
                event.set_start(transform.apply(start));
                event.set_end(transform.apply(end));
                count += 1;
            }
        }
        count
    }
}
