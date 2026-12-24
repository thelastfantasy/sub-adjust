use crate::encoding::{self as text, TextFormat};
use crate::event::{Document, Event};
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

    pub fn parse(src: &str, format: TextFormat) -> Result<Self, Error> {
        let all: Vec<&str> = text::lines(src).collect();
        let trailing_blank = all.last().is_some_and(|l| l.trim().is_empty());

        let mut blocks = Vec::new();
        for group in all.split(|l| l.trim().is_empty()).filter(|g| !g.is_empty()) {
            blocks.push(match parse_cue(group) {
                Some(cue) => Block::Cue(cue),
                None => Block::Raw(group.iter().map(|s| s.to_string()).collect()),
            });
        }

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

impl Document for SrtDocument {
    type Event = Cue;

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

fn parse_cue(group: &[&str]) -> Option<Cue> {
    let (index, timing, rest) = if group[0].contains("-->") {
        (None, group[0], &group[1..])
    } else if group.len() >= 2 && group[1].contains("-->") {
        (Some(group[0].trim().to_owned()), group[1], &group[2..])
    } else {
        return None;
    };

    let (start, end_part) = timing.split_once("-->")?;
    let end_part = end_part.trim_start();
    let split = end_part.find(char::is_whitespace).unwrap_or(end_part.len());
    let (end, settings) = end_part.split_at(split);

    Some(Cue {
        index,
        start: Timestamp::parse(start).ok()?,
        end: Timestamp::parse(end).ok()?,
        settings: settings.trim_end().to_owned(),
        lines: rest.iter().map(|s| s.to_string()).collect(),
    })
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

    #[test]
    fn rejects_non_srt() {
        assert!(SrtDocument::parse("hello\nworld\n", TextFormat::default()).is_err());
    }
}
