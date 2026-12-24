use crate::encoding::{self as text, TextFormat};
use crate::event::{Document, Event, sort_slots};
use crate::filter::Filter;
use crate::markup::RichText;
use crate::{Error, Timestamp};

/// 一条 SRT 字幕。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    /// 序号行原文；保留原值，不自动重排。
    pub index: Option<String>,
    pub start: Timestamp,
    pub end: Timestamp,
    /// 结束时间之后的附加内容（如 `X1:... Y1:...` 坐标），原样保留。
    pub settings: String,
    pub lines: Vec<String>,
}

impl Cue {
    pub fn new(start: Timestamp, end: Timestamp, text: &RichText) -> Self {
        Self {
            index: None,
            start,
            end,
            settings: String::new(),
            lines: text.to_srt(),
        }
    }
}

impl Event for Cue {
    fn start(&self) -> Timestamp {
        self.start
    }

    fn end(&self) -> Timestamp {
        self.end
    }

    fn set_start(&mut self, t: Timestamp) {
        self.start = t;
    }

    fn set_end(&mut self, t: Timestamp) {
        self.end = t;
    }

    fn text(&self) -> RichText {
        RichText::parse_srt(&self.lines)
    }

    fn set_text(&mut self, text: &RichText) {
        self.lines = text.to_srt();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Cue(Cue),
    /// 无法识别为字幕的段落，原样保留。
    Raw(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrtDocument {
    pub blocks: Vec<Block>,
    pub format: TextFormat,
    trailing_blank: bool,
}

impl SrtDocument {
    pub fn new(cues: Vec<Cue>) -> Self {
        Self {
            blocks: cues.into_iter().map(Block::Cue).collect(),
            format: TextFormat::default(),
            trailing_blank: true,
        }
    }

    /// 逐行解析。能解析为 `时间 --> 时间` 的行开始一条新字幕，其前一行若为序号则归入该字幕；
    /// 空行结束当前字幕的正文。不依赖空行分段，因此缺少空行的文件也能正确拆分；
    /// 不属于任何字幕的行作为 [`Block::Raw`] 原样保留。
    pub fn parse(src: &str, format: TextFormat) -> Result<Self, Error> {
        let all: Vec<&str> = text::lines(src).collect();
        let trailing_blank = all.last().is_some_and(|l| l.trim().is_empty());

        let mut blocks = Vec::new();
        let mut cue: Option<Cue> = None;
        let mut raw: Vec<String> = Vec::new();

        let flush_raw = |raw: &mut Vec<String>, blocks: &mut Vec<Block>| {
            if !raw.is_empty() {
                blocks.push(Block::Raw(std::mem::take(raw)));
            }
        };

        for line in all {
            if let Some((start, end, settings)) = parse_timing(line) {
                let index = if raw.last().is_some_and(|l| is_index(l)) {
                    raw.pop().map(|l| l.trim().to_owned())
                } else {
                    // 上一条字幕后缺少空行：只有紧接着的数字正好是下一个序号时才视为序号
                    cue.as_mut().and_then(|c| {
                        let next = c.index.as_deref()?.trim().parse::<u64>().ok()? + 1;
                        let last = c.lines.last()?;
                        (is_index(last) && last.trim().parse::<u64>().ok() == Some(next))
                            .then(|| c.lines.pop().unwrap().trim().to_owned())
                    })
                };
                blocks.extend(cue.take().map(Block::Cue));
                flush_raw(&mut raw, &mut blocks);
                cue = Some(Cue {
                    index,
                    start,
                    end,
                    settings,
                    lines: Vec::new(),
                });
            } else if line.trim().is_empty() {
                blocks.extend(cue.take().map(Block::Cue));
                flush_raw(&mut raw, &mut blocks);
            } else if let Some(c) = cue.as_mut() {
                c.lines.push(line.to_owned());
            } else {
                raw.push(line.to_owned());
            }
        }
        blocks.extend(cue.take().map(Block::Cue));
        flush_raw(&mut raw, &mut blocks);

        if !blocks.iter().any(|b| matches!(b, Block::Cue(_))) && !blocks.is_empty() {
            return Err(Error::Parse {
                line: 1,
                message: "未找到任何 SRT 时间轴行".into(),
            });
        }

        Ok(Self {
            blocks,
            format,
            trailing_blank,
        })
    }
}

impl SrtDocument {
    /// 各条字幕所在的块位置。
    fn cue_slots(&self) -> Vec<usize> {
        self.blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, Block::Cue(_)))
            .map(|(i, _)| i)
            .collect()
    }

    /// 按顺序重新编号为 1、2、3……（增删、排序后可调用）。
    pub fn renumber(&mut self) {
        for (i, cue) in self.events_mut().enumerate() {
            cue.index = Some((i + 1).to_string());
        }
    }
}

impl Document for SrtDocument {
    type Event = Cue;

    fn new_event(&self, start: Timestamp, end: Timestamp, text: &RichText) -> Cue {
        Cue::new(start, end, text)
    }

    fn insert(&mut self, index: usize, event: Cue) {
        let slots = self.cue_slots();
        let at = match slots.get(index) {
            Some(&slot) => slot,
            None => slots.last().map_or(self.blocks.len(), |&last| last + 1),
        };
        self.blocks.insert(at, Block::Cue(event));
    }

    fn push(&mut self, event: Cue) {
        // 常见的逐条追加：直接定位最后一条字幕，避免每次统计条数
        let at = self
            .blocks
            .iter()
            .rposition(|b| matches!(b, Block::Cue(_)))
            .map_or(self.blocks.len(), |last| last + 1);
        self.blocks.insert(at, Block::Cue(event));
    }

    fn remove(&mut self, index: usize) -> Option<Cue> {
        let slot = *self.cue_slots().get(index)?;
        match self.blocks.remove(slot) {
            Block::Cue(cue) => Some(cue),
            Block::Raw(_) => unreachable!("cue_slots 只包含字幕块"),
        }
    }

    fn remove_where(&mut self, filter: &dyn Filter) -> usize {
        let before = self.blocks.len();
        self.blocks.retain(|b| !matches!(b, Block::Cue(c) if filter.matches(c)));
        before - self.blocks.len()
    }

    fn sort_by_time(&mut self) {
        let slots = self.cue_slots();
        sort_slots(&mut self.blocks, &slots, |b| match b {
            Block::Cue(c) => c,
            Block::Raw(_) => unreachable!("cue_slots 只包含字幕块"),
        });
    }

    fn events(&self) -> impl Iterator<Item = &Cue> {
        self.blocks.iter().filter_map(|b| match b {
            Block::Cue(c) => Some(c),
            Block::Raw(_) => None,
        })
    }

    fn events_mut(&mut self) -> impl Iterator<Item = &mut Cue> {
        self.blocks.iter_mut().filter_map(|b| match b {
            Block::Cue(c) => Some(c),
            Block::Raw(_) => None,
        })
    }

    fn text_format(&self) -> &TextFormat {
        &self.format
    }

    fn to_text(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        for (i, block) in self.blocks.iter().enumerate() {
            if i > 0 {
                out.push(String::new());
            }
            match block {
                Block::Cue(cue) => {
                    out.extend(cue.index.clone());
                    out.push(format!(
                        "{} --> {}{}",
                        cue.start.to_srt(),
                        cue.end.to_srt(),
                        cue.settings
                    ));
                    out.extend(cue.lines.iter().cloned());
                }
                Block::Raw(lines) => out.extend(lines.iter().cloned()),
            }
        }
        if self.trailing_blank && !out.is_empty() {
            out.push(String::new());
        }
        text::join_lines(out, &self.format)
    }
}

/// 解析时间轴行 `开始 --> 结束[ 附加内容]`，两侧都必须是合法时间。
fn parse_timing(line: &str) -> Option<(Timestamp, Timestamp, String)> {
    let (start, end_part) = line.split_once("-->")?;
    let end_part = end_part.trim_start();
    let split = end_part.find(char::is_whitespace).unwrap_or(end_part.len());
    let (end, settings) = end_part.split_at(split);
    Some((
        Timestamp::parse(start).ok()?,
        Timestamp::parse(end).ok()?,
        settings.trim_end().to_owned(),
    ))
}

fn is_index(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "1\n00:00:24,500 --> 00:00:25,000\n第一行\n第二行\n\n2\n00:01:00,000 --> 00:01:02,345 X1:10 X2:20\n<i>hi</i>\n\n";

    #[test]
    fn parse_and_roundtrip() {
        let doc = SrtDocument::parse(SAMPLE, TextFormat::default()).unwrap();
        let cues: Vec<_> = doc.events().collect();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].lines, ["第一行", "第二行"]);
        assert_eq!(cues[1].end.as_millis(), 62_345);
        assert_eq!(cues[1].settings, " X1:10 X2:20");
        assert_eq!(doc.to_text(), SAMPLE);
    }

    #[test]
    fn lenient_timing_and_missing_index() {
        let doc = SrtDocument::parse("00:00:01,5 --> 00:00:02\ntext\n", TextFormat::default()).unwrap();
        let cue = doc.events().next().unwrap();
        assert_eq!(cue.index, None);
        assert_eq!((cue.start.as_millis(), cue.end.as_millis()), (1500, 2000));
    }

    #[test]
    fn rich_text() {
        let doc = SrtDocument::parse(SAMPLE, TextFormat::default()).unwrap();
        let cue = doc.events().nth(1).unwrap();
        assert_eq!(cue.text().to_ass(), "{\\i1}hi{\\i0}");
        assert_eq!(doc.events().next().unwrap().text().plain(), "第一行\n第二行");
    }

    fn texts(doc: &SrtDocument) -> Vec<(Option<&str>, i64, String)> {
        doc.events()
            .map(|c| (c.index.as_deref(), c.start.as_millis(), c.text().plain()))
            .collect()
    }

    #[test]
    fn missing_blank_line_between_cues() {
        let src = "1\n00:00:01,000 --> 00:00:02,000\n第一行\n2\n00:00:03,000 --> 00:00:04,000\n第二条\n";
        let doc = SrtDocument::parse(src, TextFormat::default()).unwrap();
        assert_eq!(
            texts(&doc),
            [(Some("1"), 1000, "第一行".into()), (Some("2"), 3000, "第二条".into())]
        );
        // 写回时补上空行
        assert_eq!(
            doc.to_text(),
            "1\n00:00:01,000 --> 00:00:02,000\n第一行\n\n2\n00:00:03,000 --> 00:00:04,000\n第二条\n"
        );
    }

    #[test]
    fn missing_blank_line_without_indices() {
        let src = "00:00:01,000 --> 00:00:02,000\nA\n00:00:03,000 --> 00:00:04,000\nB\n";
        let doc = SrtDocument::parse(src, TextFormat::default()).unwrap();
        assert_eq!(texts(&doc), [(None, 1000, "A".into()), (None, 3000, "B".into())]);
    }

    #[test]
    fn numeric_text_is_not_mistaken_for_index() {
        // 台词本身是数字，且不是下一个序号
        let src = "1\n00:00:01,000 --> 00:00:02,000\n倒数\n10\n2\n00:00:03,000 --> 00:00:04,000\nB\n";
        let doc = SrtDocument::parse(src, TextFormat::default()).unwrap();
        assert_eq!(
            texts(&doc),
            [(Some("1"), 1000, "倒数\n10".into()), (Some("2"), 3000, "B".into())]
        );
    }

    #[test]
    fn arrow_in_text_is_not_a_timing_line() {
        let src = "1\n00:00:01,000 --> 00:00:02,000\nA --> B\n";
        let doc = SrtDocument::parse(src, TextFormat::default()).unwrap();
        assert_eq!(texts(&doc), [(Some("1"), 1000, "A --> B".into())]);
        assert_eq!(doc.to_text(), src);
    }

    #[test]
    fn stray_lines_are_preserved() {
        let src =
            "WEBVTT-ish header\n\n1\n00:00:01,000 --> 00:00:02,000\nA\n\n\n\n2\n00:00:03,000 --> 00:00:04,000\nB\n";
        let doc = SrtDocument::parse(src, TextFormat::default()).unwrap();
        assert_eq!(doc.events().count(), 2);
        assert!(matches!(&doc.blocks[0], Block::Raw(l) if l == &["WEBVTT-ish header"]));
        // 多余的空行被规范为一个，其余内容不变
        assert_eq!(
            doc.to_text(),
            "WEBVTT-ish header\n\n1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n00:00:03,000 --> 00:00:04,000\nB\n"
        );
    }

    #[test]
    fn rejects_non_srt() {
        assert!(SrtDocument::parse("hello\nworld\n", TextFormat::default()).is_err());
    }
}
