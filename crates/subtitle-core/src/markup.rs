//! 与格式无关的字幕文本模型。
//!
//! 文本被解析为 [`Span`] 序列：普通文字、换行、样式标签。SRT 的 `<i>`、
//! ASS 的 `{\i1}` 解析后都是 [`Tag::Italic`]，格式转换只需"按一种格式解析、
//! 按另一种格式输出"。目标格式不支持的标签在输出时丢弃；ASS 中无法识别的
//! 覆盖标签以 [`Tag::Unknown`] 原样保留。

use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tag {
    Italic(bool),
    Bold(bool),
    Underline(bool),
    Strike(bool),
    /// 主颜色；`None` 表示恢复默认颜色。
    Color(Option<Rgb>),
    /// 小键盘方位对齐 1~9（`\anN`）。
    Align(u8),
    /// 未识别的 ASS 覆盖标签，保存反斜杠之后的原文，如 `blur3`。
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Span {
    Text(String),
    LineBreak,
    Tag(Tag),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RichText(pub Vec<Span>);

impl RichText {
    pub fn spans(&self) -> &[Span] {
        &self.0
    }

    fn push_text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        match self.0.last_mut() {
            Some(Span::Text(t)) => t.push_str(s),
            _ => self.0.push(Span::Text(s.to_owned())),
        }
    }

    /// 去掉所有标签后的纯文本，换行用 `\n`。
    pub fn plain(&self) -> String {
        let mut out = String::new();
        for span in &self.0 {
            match span {
                Span::Text(t) => out.push_str(t),
                Span::LineBreak => out.push('\n'),
                Span::Tag(_) => {}
            }
        }
        out
    }

    pub fn tags(&self) -> impl Iterator<Item = &Tag> {
        self.0.iter().filter_map(|s| match s {
            Span::Tag(t) => Some(t),
            _ => None,
        })
    }

    // ---- ASS ----

    /// 解析 ASS 文本。`\N` 为换行；`{...}` 为覆盖标签块，块内不以 `\` 开头的内容视为注释并丢弃。
    pub fn parse_ass(s: &str) -> Self {
        let mut out = Self::default();
        let mut rest = s;
        while !rest.is_empty() {
            let next_brace = rest.find('{');
            let next_break = rest.find("\\N");
            match (next_brace, next_break) {
                (Some(b), nb) if nb.is_none_or(|n| b < n) => {
                    out.push_text(&rest[..b]);
                    let Some(close) = rest[b..].find('}') else {
                        out.push_text(&rest[b..]);
                        break;
                    };
                    parse_override_block(&rest[b + 1..b + close], &mut out);
                    rest = &rest[b + close + 1..];
                }
                (_, Some(n)) => {
                    out.push_text(&rest[..n]);
                    out.0.push(Span::LineBreak);
                    rest = &rest[n + 2..];
                }
                (None, None) => {
                    out.push_text(rest);
                    break;
                }
                _ => unreachable!(),
            }
        }
        out
    }

    /// 输出 ASS 文本，相邻的标签合并到同一个 `{}` 中。
    pub fn to_ass(&self) -> String {
        let mut out = String::new();
        let mut in_block = false;
        for span in &self.0 {
            match span {
                Span::Tag(tag) => {
                    if !in_block {
                        out.push('{');
                        in_block = true;
                    }
                    write_ass_tag(tag, &mut out);
                }
                other => {
                    if in_block {
                        out.push('}');
                        in_block = false;
                    }
                    match other {
                        Span::Text(t) => out.push_str(t),
                        Span::LineBreak => out.push_str("\\N"),
                        Span::Tag(_) => unreachable!(),
                    }
                }
            }
        }
        if in_block {
            out.push('}');
        }
        out
    }

    // ---- SRT ----

    /// 解析 SRT 文本行。支持 `<i> <b> <u> <s> <font color>` 以及播放器通用的 `{\anN}`；
    /// 其他尖括号内容按普通文字保留。
    pub fn parse_srt<S: AsRef<str>>(lines: &[S]) -> Self {
        let mut out = Self::default();
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                out.0.push(Span::LineBreak);
            }
            parse_srt_line(line.as_ref(), &mut out);
        }
        out
    }

    /// 输出 SRT 文本行。SRT 不支持的标签被丢弃。
    pub fn to_srt(&self) -> Vec<String> {
        let mut lines = vec![String::new()];
        for span in &self.0 {
            let cur = lines.last_mut().unwrap();
            match span {
                Span::Text(t) => cur.push_str(t),
                Span::LineBreak => lines.push(String::new()),
                Span::Tag(tag) => write_srt_tag(tag, cur),
            }
        }
        lines
    }
}

fn parse_override_block(block: &str, out: &mut RichText) {
    // `{note}` 这类不含反斜杠的块是注释
    let Some(first) = block.find('\\') else { return };
    for raw in block[first + 1..].split('\\') {
        let raw = raw.trim();
        if !raw.is_empty() {
            out.0.push(Span::Tag(parse_ass_tag(raw)));
        }
    }
}

fn parse_ass_tag(raw: &str) -> Tag {
    let flag = |rest: &str| match rest {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    };
    let known = if let Some(n) = raw.strip_prefix("an") {
        n.parse().ok().filter(|n| (1..=9).contains(n)).map(Tag::Align)
    } else if let Some(c) = raw.strip_prefix("1c").or_else(|| raw.strip_prefix('c')) {
        parse_ass_color(c).map(Tag::Color)
    } else {
        match raw.split_at(raw.chars().next().map_or(0, char::len_utf8)) {
            ("i", r) => flag(r).map(Tag::Italic),
            ("b", r) => flag(r).map(Tag::Bold),
            ("u", r) => flag(r).map(Tag::Underline),
            ("s", r) => flag(r).map(Tag::Strike),
            _ => None,
        }
    };
    known.unwrap_or_else(|| Tag::Unknown(raw.to_owned()))
}

/// `&HBBGGRR&` → Some(Rgb)，空串 → None（恢复默认）。
fn parse_ass_color(s: &str) -> Option<Option<Rgb>> {
    if s.is_empty() {
        return Some(None);
    }
    let hex = s
        .strip_prefix("&H")
        .or_else(|| s.strip_prefix("&h"))?
        .trim_end_matches('&');
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Some(Rgb(v as u8, (v >> 8) as u8, (v >> 16) as u8)))
}

fn write_ass_tag(tag: &Tag, out: &mut String) {
    let flag = |b: bool| if b { 1 } else { 0 };
    let _ = match tag {
        Tag::Italic(b) => write!(out, "\\i{}", flag(*b)),
        Tag::Bold(b) => write!(out, "\\b{}", flag(*b)),
        Tag::Underline(b) => write!(out, "\\u{}", flag(*b)),
        Tag::Strike(b) => write!(out, "\\s{}", flag(*b)),
        Tag::Color(Some(Rgb(r, g, b))) => write!(out, "\\c&H{b:02X}{g:02X}{r:02X}&"),
        Tag::Color(None) => write!(out, "\\c"),
        Tag::Align(n) => write!(out, "\\an{n}"),
        Tag::Unknown(raw) => write!(out, "\\{raw}"),
    };
}

fn parse_srt_line(line: &str, out: &mut RichText) {
    let mut rest = line;
    while let Some(pos) = rest.find(['<', '{']) {
        out.push_text(&rest[..pos]);
        let after = &rest[pos..];
        let close = if after.starts_with('<') { '>' } else { '}' };
        let Some(end) = after.find(close) else {
            out.push_text(after);
            return;
        };
        match parse_srt_tag(&after[..=end]) {
            Some(tag) => out.0.push(Span::Tag(tag)),
            None => out.push_text(&after[..=end]),
        }
        rest = &after[end + 1..];
    }
    out.push_text(rest);
}

fn parse_srt_tag(tag: &str) -> Option<Tag> {
    if let Some(inner) = tag.strip_prefix("{\\an").and_then(|t| t.strip_suffix('}')) {
        return inner.parse().ok().filter(|n| (1..=9).contains(n)).map(Tag::Align);
    }
    let inner = tag.strip_prefix('<')?.strip_suffix('>')?.trim().to_ascii_lowercase();
    let (closing, name) = match inner.strip_prefix('/') {
        Some(n) => (true, n.trim().to_owned()),
        None => (false, inner),
    };
    match name.as_str() {
        "i" => Some(Tag::Italic(!closing)),
        "b" => Some(Tag::Bold(!closing)),
        "u" => Some(Tag::Underline(!closing)),
        "s" => Some(Tag::Strike(!closing)),
        "font" if closing => Some(Tag::Color(None)),
        n if !closing && n.starts_with("font") => {
            let value = n.split("color=").nth(1)?;
            let hex = value.trim_start_matches(['"', '\'', ' ', '#']);
            let hex = hex.get(..6).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
            let v = u32::from_str_radix(hex, 16).ok()?;
            Some(Tag::Color(Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))))
        }
        _ => None,
    }
}

fn write_srt_tag(tag: &Tag, out: &mut String) {
    let close = |b: bool| if b { "" } else { "/" };
    let _ = match tag {
        Tag::Italic(b) => write!(out, "<{}i>", close(*b)),
        Tag::Bold(b) => write!(out, "<{}b>", close(*b)),
        Tag::Underline(b) => write!(out, "<{}u>", close(*b)),
        Tag::Strike(b) => write!(out, "<{}s>", close(*b)),
        Tag::Color(Some(Rgb(r, g, b))) => write!(out, "<font color=\"#{r:02x}{g:02x}{b:02x}\">"),
        Tag::Color(None) => write!(out, "</font>"),
        Tag::Align(n) => write!(out, "{{\\an{n}}}"),
        Tag::Unknown(_) => Ok(()),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ass_roundtrip() {
        for s in [
            "plain",
            "{\\i1}斜体{\\i0}\\N第二行",
            "{\\an8\\blur3\\pos(10,20)}top",
            "a{\\c&H0080FF&}b{\\c}c",
            "{unclosed",
        ] {
            assert_eq!(RichText::parse_ass(s).to_ass(), s, "{s}");
        }
    }

    #[test]
    fn ass_structure() {
        let t = RichText::parse_ass("{\\i1\\fad(100,200)}x{注释}y\\Nz");
        assert_eq!(
            t.0,
            [
                Span::Tag(Tag::Italic(true)),
                Span::Tag(Tag::Unknown("fad(100,200)".into())),
                Span::Text("xy".into()),
                Span::LineBreak,
                Span::Text("z".into()),
            ]
        );
        assert_eq!(t.plain(), "xy\nz");
    }

    #[test]
    fn srt_parse_and_convert() {
        let t = RichText::parse_srt(&["{\\an8}<i>斜体</i> <FONT color=\"#ff8000\">色</font>", "a < b"]);
        assert_eq!(t.to_ass(), "{\\an8\\i1}斜体{\\i0} {\\c&H0080FF&}色{\\c}\\Na < b");
        assert_eq!(
            t.to_srt(),
            ["{\\an8}<i>斜体</i> <font color=\"#ff8000\">色</font>", "a < b"]
        );
    }

    #[test]
    fn unknown_tags_dropped_for_srt() {
        let t = RichText::parse_ass("{\\blur3\\b1}x{\\b0}");
        assert_eq!(t.to_srt(), ["<b>x</b>"]);
    }
}
