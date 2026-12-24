//! 格式转换。
//!
//! 转换器只依赖 [`Document`] / [`Event`] 抽象：读出每条字幕的时间与 [`RichText`]，
//! 再用目标格式构造。因此 [`ToAss`]、[`ToSrt`] 可接受任何格式的文档。

use crate::Error;
use crate::ass::{AssDocument, AssEvent, Line, Section};
use crate::encoding::TextFormat;
use crate::event::{Document, Event};
use crate::markup::Tag;
use crate::srt::{Cue, SrtDocument};

pub trait Converter<Src: ?Sized> {
    type Output;

    fn convert(&self, src: &Src) -> Result<Self::Output, Error>;
}

/// 默认的 ASS 元数据模板。`{filename}` 会被替换为不含扩展名的文件名。
pub const DEFAULT_TEMPLATE: &str = "\
[Script Info]
Title: {filename}
ScriptType: v4.00+
WrapStyle: 0
ScaledBorderAndShadow: yes
YCbCr Matrix: None
PlayResX: 1280
PlayResY: 720

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,方正隶变_GBK,48,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,-1,0,0,0,100,100,0,0,1,2,0,2,10,10,10,1
";

const EVENT_FORMAT: &[&str] = &[
    "Layer", "Start", "End", "Style", "Name", "MarginL", "MarginR", "MarginV", "Effect", "Text",
];

/// 转换为 ASS：以 `template` 提供 `[Script Info]`、样式等元数据，所有字幕使用模板中选出的样式。
pub struct ToAss<'a> {
    pub template: &'a str,
    /// 替换模板中的 `{filename}`。
    pub filename: &'a str,
}

#[derive(Debug)]
pub struct Converted {
    pub document: AssDocument,
    /// 使用的样式名。
    pub style: String,
    /// 原字幕中含有 `{\anN}` 定位标签，可能需要人工检查。
    pub has_positioning: bool,
}

/// 选择样式：只有一个时用它；多个时取第一个名称含 `default`（不区分大小写）的；都没有则取第一个。
pub fn pick_style<'a>(names: &[&'a str]) -> Option<&'a str> {
    names
        .iter()
        .find(|n| n.to_ascii_lowercase().contains("default"))
        .or_else(|| names.first())
        .copied()
}

impl<D: Document> Converter<D> for ToAss<'_> {
    type Output = Converted;

    fn convert(&self, src: &D) -> Result<Converted, Error> {
        let mut doc = AssDocument::parse(
            &self.template.replace("{filename}", self.filename),
            TextFormat::default(),
        )?;
        let style = pick_style(&doc.style_names()).unwrap_or("Default").to_owned();

        if doc.section("Events").is_none() {
            if let Some(last) = doc.sections.last_mut()
                && !matches!(last.lines.last(), Some(Line::Raw(l)) if l.trim().is_empty())
            {
                last.lines.push(Line::Raw(String::new()));
            }
            doc.sections.push(Section::new("Events"));
        }
        let events = doc.section_mut("Events").unwrap();
        let format = match events.format() {
            Some(f) => f,
            None => events.push_format(EVENT_FORMAT),
        };

        let mut has_positioning = false;
        for ev in src.events() {
            let text = ev.text();
            has_positioning |= text.tags().any(|t| matches!(t, Tag::Align(_)));
            let kind = if ev.is_comment() { "Comment" } else { "Dialogue" };
            events.lines.push(Line::Event(AssEvent::new(
                kind,
                format.clone(),
                ev.start(),
                ev.end(),
                &style,
                &text,
            )));
        }

        Ok(Converted {
            document: doc,
            style,
            has_positioning,
        })
    }
}

/// 转换为 SRT：注释被跳过，SRT 不支持的标签被丢弃，序号从 1 开始重排。
pub struct ToSrt;

impl<D: Document> Converter<D> for ToSrt {
    type Output = SrtDocument;

    fn convert(&self, src: &D) -> Result<SrtDocument, Error> {
        let cues = src
            .events()
            .filter(|e| !e.is_comment())
            .enumerate()
            .map(|(i, e)| Cue {
                index: Some((i + 1).to_string()),
                ..Cue::new(e.start(), e.end(), &e.text())
            })
            .collect();
        Ok(SrtDocument::new(cues))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_selection() {
        assert_eq!(pick_style(&["Main"]), Some("Main"));
        assert_eq!(pick_style(&["Sign", "MyDefault", "Default"]), Some("MyDefault"));
        assert_eq!(pick_style(&["A", "B"]), Some("A"));
        assert_eq!(pick_style(&[]), None);
    }

    #[test]
    fn srt_to_ass() {
        let srt = SrtDocument::parse(
            "1\n00:00:24,500 --> 00:00:25,005\n第一行\n<i>第二行</i>\n",
            TextFormat::default(),
        )
        .unwrap();
        let out = ToAss {
            template: DEFAULT_TEMPLATE,
            filename: "ep01",
        }
        .convert(&srt)
        .unwrap();
        let text = out.document.to_text();
        assert!(text.contains("Title: ep01\n"));
        assert!(text.ends_with(
            "\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
             Dialogue: 0,0:00:24.50,0:00:25.01,Default,,0,0,0,,第一行\\N{\\i1}第二行{\\i0}\n"
        ));
        assert!(!out.has_positioning);
    }

    #[test]
    fn ass_to_srt() {
        let ass = AssDocument::parse(
            "[Events]\nFormat: Layer, Start, End, Style, Text\n\
             Comment: 0,0:00:00.00,0:00:01.00,Default,note\n\
             Dialogue: 0,0:00:01.00,0:00:02.50,Default,{\\an8\\blur2}上\\N{\\i1}下{\\i0}\n",
            TextFormat::default(),
        )
        .unwrap();
        let srt = ToSrt.convert(&ass).unwrap();
        assert_eq!(
            srt.to_text(),
            "1\n00:00:01,000 --> 00:00:02,500\n{\\an8}上\n<i>下</i>\n\n"
        );
    }
}
