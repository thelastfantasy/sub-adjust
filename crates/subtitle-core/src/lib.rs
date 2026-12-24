//! SRT / ASS / SSA 字幕的解析、时间轴变换与格式转换。
//!
//! 核心抽象：
//! - [`Event`] / [`Document`]：一条字幕 / 一个字幕文件应具备的能力，SRT 与 ASS/SSA 各自实现；
//! - [`Transform`]：时间点映射（平移、帧率换算……），可组合；
//! - [`Filter`]：选择要处理的字幕（图层、样式、注释……），可组合；
//! - [`RichText`]：与格式无关的字幕文本（文字、换行、样式标签）；
//! - [`convert::Converter`]：基于以上抽象的格式转换。
//!
//! 所有操作都基于结构化数据，不在原始文本上做正则替换。

pub mod ass;
pub mod convert;
pub mod encoding;
pub mod event;
pub mod filter;
pub mod markup;
pub mod srt;
pub mod time;
pub mod transform;

use std::path::Path;

pub use ass::{AssDocument, AssEvent};
pub use encoding::TextFormat;
pub use event::{Document, Event};
pub use filter::{Filter, FilterExt};
pub use markup::RichText;
pub use srt::{Cue, SrtDocument};
pub use time::Timestamp;
pub use transform::{Rescale, Shift, Transform, TransformExt};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("无效的时间戳: {0:?}")]
    InvalidTimestamp(String),
    #[error("第 {line} 行: {message}")]
    Parse { line: usize, message: String },
    #[error("缺少字段: {0}")]
    MissingField(String),
    #[error("不支持的文件类型: {0}")]
    UnsupportedFormat(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Srt,
    Ass,
    Ssa,
}

impl Format {
    pub const EXTENSIONS: &[&str] = &["srt", "ass", "ssa"];

    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "srt" => Some(Self::Srt),
            "ass" => Some(Self::Ass),
            "ssa" => Some(Self::Ssa),
            _ => None,
        }
    }
}

/// 把对 [`Subtitle`] 的调用分派到具体格式的文档。
macro_rules! dispatch {
    ($self:expr, $doc:ident => $body:expr) => {
        match $self {
            Subtitle::Srt($doc) => $body,
            Subtitle::Ass($doc) => $body,
        }
    };
}

/// 任意受支持格式的字幕文档，按扩展名分派到具体的 [`Document`] 实现。
///
/// 提供与 [`Document`] 对应的完整增删查改操作，调用方无需区分具体格式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subtitle {
    Srt(SrtDocument),
    Ass(AssDocument),
}

impl Subtitle {
    pub fn parse(src: &str, format: Format, text_format: TextFormat) -> Result<Self, Error> {
        Ok(match format {
            Format::Srt => Self::Srt(SrtDocument::parse(src, text_format)?),
            Format::Ass | Format::Ssa => Self::Ass(AssDocument::parse(src, text_format)?),
        })
    }

    /// 读取文件，自动识别编码；格式由扩展名决定。
    pub fn load(path: &Path) -> Result<Self, Error> {
        let format = Format::from_path(path).ok_or_else(|| Error::UnsupportedFormat(path.display().to_string()))?;
        let bytes = std::fs::read(path)?;
        let (src, text_format) = encoding::decode(&bytes);
        Self::parse(&src, format, text_format)
    }

    /// 以原文件的编码、BOM、换行风格写出。
    pub fn save(&self, path: &Path) -> Result<(), Error> {
        match self {
            Self::Srt(d) => save(d, path),
            Self::Ass(d) => save(d, path),
        }
    }

    /// 以 trait object 访问底层文档的事件。
    pub fn events(&self) -> Box<dyn Iterator<Item = &dyn Event> + '_> {
        match self {
            Self::Srt(d) => Box::new(d.events().map(|e| e as &dyn Event)),
            Self::Ass(d) => Box::new(d.events().map(|e| e as &dyn Event)),
        }
    }

    pub fn to_text(&self) -> String {
        match self {
            Self::Srt(d) => d.to_text(),
            Self::Ass(d) => d.to_text(),
        }
    }

    pub fn text_format(&self) -> &TextFormat {
        match self {
            Self::Srt(d) => d.text_format(),
            Self::Ass(d) => d.text_format(),
        }
    }

    /// 可修改地遍历所有字幕。
    pub fn events_mut(&mut self) -> Box<dyn Iterator<Item = &mut dyn Event> + '_> {
        match self {
            Self::Srt(d) => Box::new(d.events_mut().map(|e| e as &mut dyn Event)),
            Self::Ass(d) => Box::new(d.events_mut().map(|e| e as &mut dyn Event)),
        }
    }

    /// 第 `index` 条字幕（从 0 开始，按文件中的顺序，ASS 的 Comment 也计入）。
    pub fn event_mut(&mut self, index: usize) -> Option<&mut dyn Event> {
        match self {
            Self::Srt(d) => d.event_mut(index).map(|e| e as &mut dyn Event),
            Self::Ass(d) => d.event_mut(index).map(|e| e as &mut dyn Event),
        }
    }

    /// 符合 `filter` 的字幕（只读）。
    pub fn select<'a>(&'a self, filter: &'a dyn Filter) -> Box<dyn Iterator<Item = &'a dyn Event> + 'a> {
        match self {
            Self::Srt(d) => Box::new(d.select(filter).map(|e| e as &dyn Event)),
            Self::Ass(d) => Box::new(d.select(filter).map(|e| e as &dyn Event)),
        }
    }

    /// 符合 `filter` 的字幕，可对其逐条应用 [`Event`] 的操作。
    pub fn select_mut<'a>(&'a mut self, filter: &'a dyn Filter) -> Box<dyn Iterator<Item = &'a mut dyn Event> + 'a> {
        match self {
            Self::Srt(d) => Box::new(d.select_mut(filter).map(|e| e as &mut dyn Event)),
            Self::Ass(d) => Box::new(d.select_mut(filter).map(|e| e as &mut dyn Event)),
        }
    }

    // ---- 增 ----

    /// 按本文档的格式新建一条字幕，插入到第 `index` 条之前（`index` 不小于条数时追加到最后），
    /// 返回插入的字幕以便继续设置属性。
    pub fn insert_new(&mut self, index: usize, start: Timestamp, end: Timestamp, text: &RichText) -> &mut dyn Event {
        let at = index.min(self.len());
        dispatch!(self, d => {
            let event = d.new_event(start, end, text);
            d.insert(at, event);
            d.event_mut(at).expect("刚刚插入") as &mut dyn Event
        })
    }

    /// 按本文档的格式新建一条字幕并追加到最后。
    pub fn push_new(&mut self, start: Timestamp, end: Timestamp, text: &RichText) -> &mut dyn Event {
        let len = self.len();
        self.insert_new(len, start, end, text)
    }

    // ---- 删 ----

    /// 删除第 `index` 条字幕，返回是否存在。
    pub fn remove(&mut self, index: usize) -> bool {
        dispatch!(self, d => d.remove(index).is_some())
    }

    /// 删除符合 `filter` 的字幕，返回删除的条数。
    pub fn remove_where(&mut self, filter: &dyn Filter) -> usize {
        dispatch!(self, d => d.remove_where(filter))
    }

    /// 删除全部字幕（保留文件头、样式等其他内容），返回删除的条数。
    pub fn clear(&mut self) -> usize {
        dispatch!(self, d => d.clear())
    }

    // ---- 查 ----

    pub fn len(&self) -> usize {
        dispatch!(self, d => d.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 第 `index` 条字幕。
    pub fn event(&self, index: usize) -> Option<&dyn Event> {
        dispatch!(self, d => d.event(index).map(|e| e as &dyn Event))
    }

    /// 第一条符合 `filter` 的字幕。
    pub fn find(&self, filter: &dyn Filter) -> Option<&dyn Event> {
        dispatch!(self, d => d.find(filter).map(|e| e as &dyn Event))
    }

    /// 第一条符合 `filter` 的字幕（可修改）。
    pub fn find_mut(&mut self, filter: &dyn Filter) -> Option<&mut dyn Event> {
        dispatch!(self, d => d.find_mut(filter).map(|e| e as &mut dyn Event))
    }

    /// 第一条符合 `filter` 的字幕的序号。
    pub fn position(&self, filter: &dyn Filter) -> Option<usize> {
        dispatch!(self, d => d.position(filter))
    }

    /// 所有符合 `filter` 的字幕的序号。
    pub fn positions(&self, filter: &dyn Filter) -> Vec<usize> {
        dispatch!(self, d => d.positions(filter))
    }

    // ---- 改 ----

    /// 按开始时间（相同时按结束时间）稳定排序。
    pub fn sort_by_time(&mut self) {
        dispatch!(self, d => d.sort_by_time())
    }

    /// 对符合 `filter` 的字幕应用 `transform`，返回调整的条数。
    pub fn retime(&mut self, transform: &dyn Transform, filter: &dyn Filter) -> usize {
        match self {
            Self::Srt(d) => d.retime(transform, filter),
            Self::Ass(d) => d.retime(transform, filter),
        }
    }
}

/// 把文档按其自身的编码、BOM、换行风格写入文件。
pub fn save(doc: &impl Document, path: &Path) -> Result<(), Error> {
    std::fs::write(path, encoding::encode(&doc.to_text(), doc.text_format()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retime_ass_by_layer() {
        let src = "[Events]\nFormat: Layer, Start, End, Text\nDialogue: 0,0:00:01.00,0:00:02.00,a\nDialogue: 1,0:00:01.00,0:00:02.00,b\nComment: 1,0:00:01.00,0:00:02.00,c\n";
        let mut sub = Subtitle::parse(src, Format::Ass, TextFormat::default()).unwrap();
        assert_eq!(sub.retime(&Shift(-1500), &filter::layers([1])), 2);
        assert_eq!(
            sub.to_text(),
            "[Events]\nFormat: Layer, Start, End, Text\nDialogue: 0,0:00:01.00,0:00:02.00,a\nDialogue: 1,0:00:00.00,0:00:00.50,b\nComment: 1,0:00:00.00,0:00:00.50,c\n"
        );
    }

    #[test]
    fn shift_single_event() {
        let src = "[Events]\nFormat: Layer, Start, End, Text\nDialogue: 0,0:00:01.00,0:00:02.00,a\nDialogue: 0,0:00:01.00,0:00:02.00,b\n";
        let mut sub = Subtitle::parse(src, Format::Ass, TextFormat::default()).unwrap();
        sub.event_mut(1).unwrap().shift(Shift::from_secs(1.5));
        assert!(sub.event_mut(2).is_none());
        assert_eq!(
            sub.to_text(),
            "[Events]\nFormat: Layer, Start, End, Text\nDialogue: 0,0:00:01.00,0:00:02.00,a\nDialogue: 0,0:00:02.50,0:00:03.50,b\n"
        );

        let mut srt = Subtitle::parse(
            "1\n00:00:01,000 --> 00:00:02,000\nx\n",
            Format::Srt,
            TextFormat::default(),
        )
        .unwrap();
        for ev in srt.events_mut() {
            ev.shift(Shift::from_millis(-80));
        }
        assert_eq!(srt.to_text(), "1\n00:00:00,920 --> 00:00:01,920\nx\n");
    }

    #[test]
    fn select_by_style() {
        let src = "[Events]\nFormat: Layer, Start, End, Style, Text\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Default,d1\n\
            Dialogue: 0,0:00:02.00,0:00:03.00,Sign,s1\n\
            Comment: 0,0:00:03.00,0:00:04.00,Default,c1\n\
            Dialogue: 0,0:00:04.00,0:00:05.00,default,d2\n\
            Dialogue: 0,0:00:05.00,0:00:06.00,Default,d3\n\
            Dialogue: 1,0:00:06.00,0:00:07.00,Default,d4\n";
        let mut sub = Subtitle::parse(src, Format::Ass, TextFormat::default()).unwrap();
        let dialogue = filter::styles(["Default"]).and(filter::not_comment());

        // Default 样式的第 4 句对白（样式名不区分大小写，Comment 不计入）
        let fourth = sub.select(&dialogue).nth(3).unwrap();
        assert_eq!(fourth.text().plain(), "d4");
        assert_eq!(sub.select(&dialogue).count(), 4);

        // 找到后直接修改
        sub.select_mut(&dialogue).nth(3).unwrap().shift(Shift::from_secs(1.0));
        assert!(sub.to_text().contains("Dialogue: 1,0:00:07.00,0:00:08.00,Default,d4"));

        // 组合条件：图层 1 的 Default
        let layer1 = filter::styles(["Default"]).and(filter::layers([1]));
        assert_eq!(
            sub.select(&layer1).map(|e| e.text().plain()).collect::<Vec<_>>(),
            ["d4"]
        );
    }

    #[test]
    fn retime_srt_rescale() {
        let mut sub = Subtitle::parse(
            "1\n00:00:25,000 --> 00:00:50,000\nx\n",
            Format::Srt,
            TextFormat::default(),
        )
        .unwrap();
        let r = Rescale {
            source_fps: 23.976,
            target_fps: 25.0,
        };
        sub.retime(&r, &filter::all());
        assert_eq!(sub.to_text(), "1\n00:00:23,976 --> 00:00:47,952\nx\n");
    }
}
