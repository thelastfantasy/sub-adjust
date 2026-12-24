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
    for raw in split_override_tags(block) {
        out.0.push(Span::Tag(parse_ass_tag(raw)));
    }
}

/// 把覆盖标签块拆成单个标签（不含开头的 `\`）。
///
/// 以 `\` 分隔，但括号内的 `\` 属于当前标签，如 `\t(0,500,\c&H0000FF&)` 是一个标签。
/// 第一个 `\` 之前的内容是注释（如 `{note}`），忽略。
fn split_override_tags(block: &str) -> Vec<&str> {
    let mut tags = Vec::new();
    let mut depth = 0usize;
    let mut start = None;
    for (i, ch) in block.char_indices() {
        match ch {
            '\\' if depth == 0 => {
                if let Some(s) = start {
                    tags.push(&block[s..i]);
                }
                start = Some(i + 1);
            }
            '(' if start.is_some() => depth += 1,
            ')' if start.is_some() => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if let Some(s) = start {
        tags.push(&block[s..]);
    }
    tags.into_iter().map(str::trim).filter(|t| !t.is_empty()).collect()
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
            SrtTag::Tag(tag) => out.0.push(Span::Tag(tag)),
            SrtTag::Ignore => {}
            SrtTag::Text => out.push_text(&after[..=end]),
        }
        rest = &after[end + 1..];
    }
    out.push_text(rest);
}

/// SRT 中尖括号 / 花括号片段的解析结果。
enum SrtTag {
    /// 可转换的样式标签。
    Tag(Tag),
    /// 认识但无法转换的标签（如只设置字体、字号的 `<font>`），丢弃，不作为文字保留。
    Ignore,
    /// 不是已知标签（如正文中的 `a < b >`），按文字保留。
    Text,
}

fn parse_srt_tag(tag: &str) -> SrtTag {
    if let Some(inner) = tag.strip_prefix("{\\an").and_then(|t| t.strip_suffix('}')) {
        return match inner.trim().parse() {
            Ok(n) if (1..=9).contains(&n) => SrtTag::Tag(Tag::Align(n)),
            _ => SrtTag::Text,
        };
    }
    let Some(inner) = tag.strip_prefix('<').and_then(|t| t.strip_suffix('>')) else {
        return SrtTag::Text;
    };
    let inner = inner.trim();
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, inner),
    };
    let name_len = inner.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(inner.len());
    let (name, attrs) = (inner[..name_len].to_ascii_lowercase(), &inner[name_len..]);
    match name.as_str() {
        "i" => SrtTag::Tag(Tag::Italic(!closing)),
        "b" => SrtTag::Tag(Tag::Bold(!closing)),
        "u" => SrtTag::Tag(Tag::Underline(!closing)),
        "s" => SrtTag::Tag(Tag::Strike(!closing)),
        "font" if closing => SrtTag::Tag(Tag::Color(None)),
        "font" => html_attrs(attrs)
            .into_iter()
            .find(|(k, _)| k == "color")
            .and_then(|(_, v)| html_color(&v))
            .map_or(SrtTag::Ignore, |rgb| SrtTag::Tag(Tag::Color(Some(rgb)))),
        _ => SrtTag::Text,
    }
}

/// 解析 HTML 风格的属性列表：`a="1" b='2' c=3 d`，等号两侧可有空格，属性名转为小写。
fn html_attrs(s: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let mut rest = s.trim_start();
    while !rest.is_empty() {
        let name_end = rest.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(rest.len());
        if name_end == 0 && !rest.starts_with('=') {
            break;
        }
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        let mut value = String::new();
        if let Some(after_eq) = rest.strip_prefix('=') {
            let after_eq = after_eq.trim_start();
            let (v, remaining) = match after_eq.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let body = &after_eq[1..];
                    let end = body.find(q).unwrap_or(body.len());
                    (&body[..end], body.get(end + 1..).unwrap_or(""))
                }
                _ => {
                    let end = after_eq.find(char::is_whitespace).unwrap_or(after_eq.len());
                    after_eq.split_at(end)
                }
            };
            value = v.to_owned();
            rest = remaining.trim_start();
        }
        if !name.is_empty() {
            attrs.push((name, value));
        }
    }
    attrs
}

/// HTML 颜色：`#rrggbb`、`#rgb`（`#` 可省略）或常见颜色名。
fn html_color(v: &str) -> Option<Rgb> {
    let v = v.trim();
    let hex = v.strip_prefix('#').unwrap_or(v);
    if hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            6 => Some(Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)),
            3 => {
                let d = |x: u32| ((x & 0xF) * 17) as u8;
                Some(Rgb(d(n >> 8), d(n >> 4), d(n)))
            }
            _ => None,
        };
    }
    let rgb = match v.to_ascii_lowercase().as_str() {
        "white" => (255, 255, 255),
        "black" => (0, 0, 0),
        "red" => (255, 0, 0),
        "lime" => (0, 255, 0),
        "green" => (0, 128, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "orange" => (255, 165, 0),
        "purple" => (128, 0, 128),
        "pink" => (255, 192, 203),
        _ => return None,
    };
    Some(Rgb(rgb.0, rgb.1, rgb.2))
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
    fn nested_backslash_in_override_tag() {
        let t = RichText::parse_ass(r"{\t(0,500,\c&H0000FF&)\i1}x");
        assert_eq!(
            t.0,
            [
                Span::Tag(Tag::Unknown(r"t(0,500,\c&H0000FF&)".into())),
                Span::Tag(Tag::Italic(true)),
                Span::Text("x".into()),
            ]
        );
        assert_eq!(t.to_ass(), r"{\t(0,500,\c&H0000FF&)\i1}x");
    }

    #[test]
    fn srt_font_variants() {
        let color = |s: &str| {
            let t = RichText::parse_srt(&[s]);
            (t.tags().find(|t| matches!(t, Tag::Color(Some(_)))).cloned(), t.plain())
        };
        let red = Some(Tag::Color(Some(Rgb(255, 0, 0))));
        assert_eq!(color(r##"<font color="#ff0000">a</font>"##), (red.clone(), "a".into()));
        assert_eq!(
            color(r##"<font color = "#ff0000">a</font>"##),
            (red.clone(), "a".into())
        );
        assert_eq!(
            color(r##"<FONT face="Arial" COLOR='red' size=20>a</font>"##),
            (red.clone(), "a".into())
        );
        assert_eq!(color(r##"<font color=#f00>a</font>"##), (red, "a".into()));
        // 无法转换的 font 丢弃，不残留在文字中
        assert_eq!(color(r##"<font face="楷体">a</font>"##), (None, "a".into()));
        // 非标签的尖括号保留为文字
        assert_eq!(RichText::parse_srt(&["1 < 2 > 0"]).plain(), "1 < 2 > 0");
    }

    #[test]
    fn html_attr_and_color_edge_cases() {
        assert_eq!(
            html_attrs(r#" a="1 2"  b='x' c=3 d e = "y" "#),
            [("a", "1 2"), ("b", "x"), ("c", "3"), ("d", ""), ("e", "y")].map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
        assert_eq!(
            html_attrs(r#"a="unterminated"#),
            [("a".to_owned(), "unterminated".to_owned())]
        );
        assert!(html_attrs("  ").is_empty());

        assert_eq!(html_color("#0f8"), Some(Rgb(0, 0xff, 0x88)));
        assert_eq!(html_color("00FF00"), Some(Rgb(0, 255, 0)));
        assert_eq!(html_color(" Grey "), Some(Rgb(128, 128, 128)));
        for bad in ["", "#12345", "#gggggg", "transparent", "rgb(1,2,3)"] {
            assert_eq!(html_color(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn override_tag_splitting_edge_cases() {
        assert_eq!(
            split_override_tags(r"\pos(10,20)\fad(100,200)"),
            ["pos(10,20)", "fad(100,200)"]
        );
        assert_eq!(split_override_tags(r"note\b1"), ["b1"]);
        assert_eq!(split_override_tags("note only"), Vec::<&str>::new());
        // 括号不配对时不崩溃，剩余部分归入最后一个标签
        assert_eq!(split_override_tags(r"\t(\i1"), [r"t(\i1"]);
        assert_eq!(split_override_tags(r"\i1)\b1"), ["i1)", "b1"]);
    }

    #[test]
    fn unknown_tags_dropped_for_srt() {
        let t = RichText::parse_ass("{\\blur3\\b1}x{\\b0}");
        assert_eq!(t.to_srt(), ["<b>x</b>"]);
    }
}
