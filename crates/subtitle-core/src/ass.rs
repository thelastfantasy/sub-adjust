//! ASS / SSA 文档模型。
//!
//! 文件按 `[Section]` 切分；凡是位于 `Format:` 行之后的 `Key: v1,v2,...` 行
//! 都会按该 Format 拆成具名字段（[`Record`]），其余行原样保留。
//! 字段的顺序、数量都以文件自身的 Format 为准，不做任何位置上的假设。
//!
//! `[Events]` 中带 Start/End 字段的记录进一步解析为 [`AssEvent`]，
//! 时间在读入时即解析为 [`Timestamp`]。未修改的字段写回时保持原文，
//! 因此只读不改的文档与原文件逐字节一致。

use std::sync::Arc;

use crate::encoding::{self as text, TextFormat};
use crate::event::{Document, Event, sort_slots};
use crate::filter::Filter;
use crate::markup::RichText;
use crate::{Error, Timestamp};

/// 新建 `[Events]` 节时使用的 Format（ASS v4.00+ 标准字段）。
pub(crate) const DEFAULT_EVENT_FORMAT: &[&str] = &[
    "Layer", "Start", "End", "Style", "Name", "MarginL", "MarginR", "MarginV", "Effect", "Text",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssDocument {
    pub sections: Vec<Section>,
    pub format: TextFormat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// 方括号内的名称，如 `Events`；文件开头、第一个节之前的内容为 `None`。
    pub name: Option<String>,
    header: Option<String>,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Format { raw: String, fields: Arc<[String]> },
    Event(AssEvent),
    Record(Record),
    Raw(String),
}

/// 一条按 Format 解析的记录，如 `Style:`。字段值保持原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub kind: String,
    format: Arc<[String]>,
    fields: Vec<String>,
}

impl Record {
    /// 以 `format` 构造一条记录，`values` 中未出现的字段留空。
    pub fn new<'a>(
        kind: impl Into<String>,
        format: Arc<[String]>,
        values: impl IntoIterator<Item = (&'a str, String)>,
    ) -> Self {
        let mut record = Self {
            kind: kind.into(),
            fields: vec![String::new(); format.len()],
            format,
        };
        for (name, value) in values {
            record.set(name, value);
        }
        record
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        self.format.iter().position(|f| f.eq_ignore_ascii_case(name))
    }

    pub fn format(&self) -> &[String] {
        &self.format
    }

    /// 按字段名（不区分大小写）取值。最后一个字段（通常是 Text）保留原样，其余去除首尾空白。
    pub fn get(&self, name: &str) -> Option<&str> {
        let i = self.index_of(name)?;
        let v = self.fields.get(i)?;
        Some(if i + 1 == self.format.len() { v } else { v.trim() })
    }

    /// 设置字段值；Format 中没有该字段时返回 false。
    pub fn set(&mut self, name: &str, value: impl Into<String>) -> bool {
        match self.index_of(name) {
            Some(i) => {
                self.fields[i] = value.into();
                true
            }
            None => false,
        }
    }

    fn to_line(&self) -> String {
        format!("{}: {}", self.kind, self.fields.join(","))
    }
}

/// `[Events]` 中的一条事件（Dialogue、Comment 等）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssEvent {
    record: Record,
    start: Timestamp,
    end: Timestamp,
}

impl AssEvent {
    fn from_record(record: Record) -> Result<Self, Error> {
        let time = |name: &str| {
            let raw = record.get(name).ok_or_else(|| Error::MissingField(name.to_owned()))?;
            Timestamp::parse(raw)
        };
        Ok(Self {
            start: time("Start")?,
            end: time("End")?,
            record,
        })
    }

    /// 以 `format` 新建一条事件，未给出的字段：Layer、Margin* 为 0，SSA 的 Marked 为 `Marked=0`，其余留空。
    pub fn new(
        kind: &str,
        format: Arc<[String]>,
        start: Timestamp,
        end: Timestamp,
        style: &str,
        text: &RichText,
    ) -> Self {
        let mut record = Record::new(
            kind,
            format,
            [
                ("Layer", "0".to_owned()),
                ("Marked", "Marked=0".to_owned()),
                ("Style", style.to_owned()),
                ("MarginL", "0".to_owned()),
                ("MarginR", "0".to_owned()),
                ("MarginV", "0".to_owned()),
                ("Text", text.to_ass()),
            ],
        );
        record.set("Start", start.to_ass());
        record.set("End", end.to_ass());
        Self { record, start, end }
    }

    pub fn kind(&self) -> &str {
        &self.record.kind
    }

    /// 底层记录，用于读写 Name、Effect、Margin 等其他字段。
    pub fn record(&self) -> &Record {
        &self.record
    }

    pub fn record_mut(&mut self) -> &mut Record {
        &mut self.record
    }

    /// 原始的 Text 字段（含覆盖标签）。
    pub fn raw_text(&self) -> &str {
        self.record.get("Text").unwrap_or_default()
    }

    fn to_line(&self) -> String {
        let mut record = self.record.clone();
        // 时间未变时保留原文写法（如 `00:00:01.00`），只在修改过时重新格式化
        for (name, t) in [("Start", self.start), ("End", self.end)] {
            if record.get(name).and_then(|raw| Timestamp::parse(raw).ok()) != Some(t) {
                record.set(name, t.to_ass());
            }
        }
        record.to_line()
    }
}

impl Event for AssEvent {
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
        RichText::parse_ass(self.raw_text())
    }

    fn set_text(&mut self, text: &RichText) {
        self.record.set("Text", text.to_ass());
    }

    /// ASS 取 `Layer` 字段；SSA 没有图层，兼容旧版行为取 `Marked=N` 中的 N。
    fn layer(&self) -> Option<i64> {
        if let Some(v) = self.record.get("Layer") {
            return v.parse().ok();
        }
        let v = self.record.get("Marked")?;
        v.strip_prefix("Marked=").unwrap_or(v).trim().parse().ok()
    }

    fn style(&self) -> Option<&str> {
        self.record.get("Style")
    }

    fn is_comment(&self) -> bool {
        self.record.kind.eq_ignore_ascii_case("Comment")
    }

    fn actor(&self) -> Option<&str> {
        self.record.get("Name")
    }

    fn effect(&self) -> Option<&str> {
        self.record.get("Effect")
    }

    fn field(&self, name: &str) -> Option<&str> {
        self.record.get(name)
    }

    fn set_layer(&mut self, layer: i64) -> bool {
        if self.record.index_of("Layer").is_some() {
            self.set_field("Layer", &layer.to_string())
        } else {
            // SSA 没有 Layer 字段，与 layer() 对应地写入 Marked
            self.set_field("Marked", &format!("Marked={layer}"))
        }
    }

    fn set_style(&mut self, style: &str) -> bool {
        self.set_field("Style", style)
    }

    fn set_actor(&mut self, actor: &str) -> bool {
        self.set_field("Name", actor)
    }

    fn set_effect(&mut self, effect: &str) -> bool {
        self.set_field("Effect", effect)
    }

    /// 仅 Dialogue 与 Comment 之间可以互相转换。
    fn set_comment(&mut self, comment: bool) -> bool {
        let kind = &self.record.kind;
        if !kind.eq_ignore_ascii_case("Dialogue") && !kind.eq_ignore_ascii_case("Comment") {
            return false;
        }
        self.record.kind = if comment { "Comment" } else { "Dialogue" }.to_owned();
        true
    }

    /// 写入字段。值中不能有换行；除最后一个字段（通常是 Text）外不能含逗号，否则会破坏行结构。
    /// 写入 Start / End 时必须是合法时间，并同步更新已解析的时间。
    fn set_field(&mut self, name: &str, value: &str) -> bool {
        let Some(i) = self.record.index_of(name) else {
            return false;
        };
        let is_last = i + 1 == self.record.format.len();
        if value.contains(['\n', '\r']) || (!is_last && value.contains(',')) {
            return false;
        }
        if name.eq_ignore_ascii_case("Start") || name.eq_ignore_ascii_case("End") {
            let Ok(t) = Timestamp::parse(value) else {
                return false;
            };
            if name.eq_ignore_ascii_case("Start") {
                self.start = t;
            } else {
                self.end = t;
            }
        }
        self.record.set(name, value)
    }
}

/// `[Events]` 节中各条事件所在的行位置。
fn event_slots(section: &Section) -> Vec<usize> {
    section
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| matches!(l, Line::Event(_)))
        .map(|(i, _)| i)
        .collect()
}

impl Section {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            header: Some(format!("[{name}]")),
            name: Some(name),
            lines: Vec::new(),
        }
    }

    pub fn is(&self, name: &str) -> bool {
        self.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name))
    }

    /// 本节第一个 Format 行定义的字段。
    pub fn format(&self) -> Option<Arc<[String]>> {
        self.lines.iter().find_map(|l| match l {
            Line::Format { fields, .. } => Some(fields.clone()),
            _ => None,
        })
    }

    pub fn push_format(&mut self, fields: &[&str]) -> Arc<[String]> {
        let fields: Arc<[String]> = fields.iter().map(|s| s.to_string()).collect();
        self.lines.push(Line::Format {
            raw: format!("Format: {}", fields.join(", ")),
            fields: fields.clone(),
        });
        fields
    }

    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.lines.iter().filter_map(|l| match l {
            Line::Record(r) => Some(r),
            Line::Event(e) => Some(&e.record),
            _ => None,
        })
    }
}

impl AssDocument {
    pub fn parse(src: &str, format: TextFormat) -> Result<Self, Error> {
        let mut sections = vec![Section {
            name: None,
            header: None,
            lines: Vec::new(),
        }];
        let mut current_format: Option<Arc<[String]>> = None;

        for (lineno, line) in text::lines(src).enumerate() {
            let err = |message: String| Error::Parse {
                line: lineno + 1,
                message,
            };
            let trimmed = line.trim();

            if let Some(name) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                sections.push(Section {
                    name: Some(name.trim().to_owned()),
                    header: Some(line.to_owned()),
                    lines: Vec::new(),
                });
                current_format = None;
                continue;
            }

            let section = sections.last_mut().expect("至少有一个节");
            let parsed = match split_key(line) {
                Some((key, value)) if key.eq_ignore_ascii_case("Format") && section.name.is_some() => {
                    let fields: Arc<[String]> = value.split(',').map(|f| f.trim().to_owned()).collect();
                    current_format = Some(fields.clone());
                    Line::Format {
                        raw: line.to_owned(),
                        fields,
                    }
                }
                Some((key, value)) if current_format.is_some() => {
                    let format = current_format.clone().unwrap();
                    let fields: Vec<String> = value.splitn(format.len(), ',').map(str::to_owned).collect();
                    if fields.len() != format.len() {
                        return Err(err(format!(
                            "字段数量与 Format 不符（需要 {} 个，实际 {} 个）",
                            format.len(),
                            fields.len()
                        )));
                    }
                    let record = Record {
                        kind: key.to_owned(),
                        format,
                        fields,
                    };
                    let is_event =
                        section.is("Events") && record.index_of("Start").is_some() && record.index_of("End").is_some();
                    if is_event {
                        Line::Event(AssEvent::from_record(record).map_err(|e| err(e.to_string()))?)
                    } else {
                        Line::Record(record)
                    }
                }
                _ => Line::Raw(line.to_owned()),
            };
            section.lines.push(parsed);
        }

        if !sections.iter().any(|s| s.is("Script Info") || s.is("Events")) {
            return Err(Error::Parse {
                line: 1,
                message: "不是有效的 ASS/SSA 文件（缺少 [Script Info] 或 [Events]）".into(),
            });
        }

        Ok(Self { sections, format })
    }

    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.is(name))
    }

    pub fn section_mut(&mut self, name: &str) -> Option<&mut Section> {
        self.sections.iter_mut().find(|s| s.is(name))
    }

    /// `[Events]` 节；不存在时在文件末尾新建（与前文空一行），缺少 Format 行时写入默认 Format。
    fn events_section_mut(&mut self) -> &mut Section {
        if self.section("Events").is_none() {
            if let Some(last) = self.sections.last_mut()
                && !matches!(last.lines.last(), Some(Line::Raw(l)) if l.trim().is_empty())
            {
                last.lines.push(Line::Raw(String::new()));
            }
            self.sections.push(Section::new("Events"));
        }
        let events = self.section_mut("Events").expect("刚刚确保存在");
        if events.format().is_none() {
            events.push_format(DEFAULT_EVENT_FORMAT);
        }
        events
    }

    /// 所有样式节（`[V4+ Styles]`、`[V4 Styles]` 等）中定义的样式名，按出现顺序。
    pub fn style_names(&self) -> Vec<&str> {
        self.sections
            .iter()
            .filter(|s| {
                s.name
                    .as_deref()
                    .is_some_and(|n| n.to_ascii_lowercase().ends_with("styles"))
            })
            .flat_map(Section::records)
            .filter(|r| r.kind.eq_ignore_ascii_case("Style"))
            .filter_map(|r| r.get("Name"))
            .collect()
    }
}

impl Document for AssDocument {
    type Event = AssEvent;

    /// 新建 Dialogue：字段按 `[Events]` 的 Format（没有时用默认 Format），
    /// 样式按 [`crate::convert::pick_style`] 从已定义的样式中选择（没有时为 `Default`）。
    fn new_event(&self, start: Timestamp, end: Timestamp, text: &RichText) -> AssEvent {
        let format = self
            .section("Events")
            .and_then(Section::format)
            .unwrap_or_else(|| DEFAULT_EVENT_FORMAT.iter().map(|s| s.to_string()).collect());
        let style = crate::convert::pick_style(&self.style_names())
            .unwrap_or("Default")
            .to_owned();
        AssEvent::new("Dialogue", format, start, end, &style, text)
    }

    fn insert(&mut self, index: usize, event: AssEvent) {
        let section = self.events_section_mut();
        let slots = event_slots(section);
        let at = match slots.get(index) {
            Some(&slot) => slot,
            None => match slots.last() {
                Some(&last) => last + 1,
                // 还没有事件：放在 Format 行之后
                None => section
                    .lines
                    .iter()
                    .position(|l| matches!(l, Line::Format { .. }))
                    .map_or(section.lines.len(), |i| i + 1),
            },
        };
        section.lines.insert(at, Line::Event(event));
    }

    fn push(&mut self, event: AssEvent) {
        // 常见的逐条追加：直接定位最后一条事件，避免每次统计条数
        let section = self.events_section_mut();
        match section.lines.iter().rposition(|l| matches!(l, Line::Event(_))) {
            Some(last) => section.lines.insert(last + 1, Line::Event(event)),
            None => {
                let at = section
                    .lines
                    .iter()
                    .position(|l| matches!(l, Line::Format { .. }))
                    .map_or(section.lines.len(), |i| i + 1);
                section.lines.insert(at, Line::Event(event));
            }
        }
    }

    fn remove(&mut self, index: usize) -> Option<AssEvent> {
        let section = self.section_mut("Events")?;
        let slot = *event_slots(section).get(index)?;
        match section.lines.remove(slot) {
            Line::Event(e) => Some(e),
            _ => unreachable!("event_slots 只包含事件行"),
        }
    }

    fn remove_where(&mut self, filter: &dyn Filter) -> usize {
        let Some(section) = self.section_mut("Events") else {
            return 0;
        };
        let before = section.lines.len();
        section
            .lines
            .retain(|l| !matches!(l, Line::Event(e) if filter.matches(e)));
        before - section.lines.len()
    }

    fn sort_by_time(&mut self) {
        if let Some(section) = self.section_mut("Events") {
            let slots = event_slots(section);
            sort_slots(&mut section.lines, &slots, |l| match l {
                Line::Event(e) => e,
                _ => unreachable!("event_slots 只包含事件行"),
            });
        }
    }

    fn events(&self) -> impl Iterator<Item = &AssEvent> {
        self.section("Events").into_iter().flat_map(|s| {
            s.lines.iter().filter_map(|l| match l {
                Line::Event(e) => Some(e),
                _ => None,
            })
        })
    }

    fn events_mut(&mut self) -> impl Iterator<Item = &mut AssEvent> {
        self.section_mut("Events").into_iter().flat_map(|s| {
            s.lines.iter_mut().filter_map(|l| match l {
                Line::Event(e) => Some(e),
                _ => None,
            })
        })
    }

    fn text_format(&self) -> &TextFormat {
        &self.format
    }

    fn to_text(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        for section in &self.sections {
            out.extend(section.header.clone());
            for line in &section.lines {
                out.push(match line {
                    Line::Format { raw, .. } | Line::Raw(raw) => raw.clone(),
                    Line::Record(r) => r.to_line(),
                    Line::Event(e) => e.to_line(),
                });
            }
        }
        text::join_lines(out, &self.format)
    }
}

/// 拆分 `Key: value`；Key 不能为空、不能含逗号，`;` 开头的注释行不算。
fn split_key(line: &str) -> Option<(&str, &str)> {
    if line.starts_with(';') || line.starts_with("!:") {
        return None;
    }
    let (key, value) = line.split_once(':')?;
    let key = key.trim();
    if key.is_empty() || key.contains(',') {
        return None;
    }
    Some((key, value.trim_start()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASS: &str = "\
[Script Info]
; comment: with colon
Title: test
ScriptType: v4.00+

[V4+ Styles]
Format: Name, Fontname, Fontsize
Style: Default,Arial,48
Style: Sign,Arial,30

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:36.50,0:00:37.00,Default,,0,0,0,,文本,带逗号 {\\an8}
Comment: 1,00:00:01.00,0:00:02.00,Sign,,0,0,0,,note
";

    fn parse(src: &str) -> AssDocument {
        AssDocument::parse(src, TextFormat::default()).unwrap()
    }

    #[test]
    fn roundtrip_is_exact() {
        assert_eq!(parse(ASS).to_text(), ASS);
    }

    #[test]
    fn typed_events() {
        let doc = parse(ASS);
        let events: Vec<_> = doc.events().collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].raw_text(), "文本,带逗号 {\\an8}");
        assert_eq!(events[0].text().plain(), "文本,带逗号 ");
        assert_eq!(events[0].start().as_millis(), 36_500);
        assert!(events[1].is_comment());
        assert_eq!(events[1].layer(), Some(1));
        assert_eq!(events[1].style(), Some("Sign"));
        assert_eq!(doc.style_names(), ["Default", "Sign"]);
    }

    #[test]
    fn only_changed_times_are_reformatted() {
        let mut doc = parse(ASS);
        let ev = doc.events_mut().nth(1).unwrap();
        ev.set_end(Timestamp::from_millis(3000));
        assert!(doc.to_text().contains("Comment: 1,00:00:01.00,0:00:03.00,Sign"));
    }

    #[test]
    fn reordered_format() {
        let src = "[Events]\nFormat: Start, End, Layer, Text\nDialogue: 0:00:01.00,0:00:02.00,3,x\n";
        let mut doc = parse(src);
        let ev = doc.events_mut().next().unwrap();
        assert_eq!(ev.layer(), Some(3));
        ev.set_start(Timestamp::from_millis(5000));
        assert_eq!(
            doc.to_text(),
            "[Events]\nFormat: Start, End, Layer, Text\nDialogue: 0:00:05.00,0:00:02.00,3,x\n"
        );
    }

    #[test]
    fn ssa_marked_layer() {
        let src = "[Script Info]\n[Events]\nFormat: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: Marked=0,0:00:21.50,0:00:21.50,Default,,0000,0000,0000,,久違了\n";
        assert_eq!(parse(src).events().next().unwrap().layer(), Some(0));
    }

    #[test]
    fn errors_carry_line_numbers() {
        let count = "[Events]\nFormat: Layer, Start, End, Text\nDialogue: 0,0:00:01.00\n";
        assert!(matches!(
            AssDocument::parse(count, TextFormat::default()),
            Err(Error::Parse { line: 3, .. })
        ));
        let time = "[Events]\nFormat: Layer, Start, End, Text\n\nDialogue: 0,0:0x:01.00,0:00:02.00,t\n";
        assert!(matches!(
            AssDocument::parse(time, TextFormat::default()),
            Err(Error::Parse { line: 4, .. })
        ));
    }
}
