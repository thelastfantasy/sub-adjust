//! 文本编码与换行风格的识别、还原。
//!
//! 读入时记录原文件的编码、BOM、换行符，写回时原样还原，
//! 使"只改时间轴"的操作不会引入无关的字节差异。

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Newline {
    Lf,
    CrLf,
}

impl Newline {
    pub fn as_str(self) -> &'static str {
        match self {
            Newline::Lf => "\n",
            Newline::CrLf => "\r\n",
        }
    }

    /// 以第一个换行符为准。
    pub fn detect(text: &str) -> Self {
        match text.find('\n') {
            Some(i) if i > 0 && text.as_bytes()[i - 1] == b'\r' => Newline::CrLf,
            _ => Newline::Lf,
        }
    }
}

/// 文件的"外壳"信息：编码、BOM、换行符、末尾是否有换行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextFormat {
    pub encoding: &'static Encoding,
    pub bom: bool,
    pub newline: Newline,
    pub trailing_newline: bool,
}

impl Default for TextFormat {
    /// UTF-8、无 BOM、LF。
    fn default() -> Self {
        Self {
            encoding: UTF_8,
            bom: false,
            newline: Newline::Lf,
            trailing_newline: true,
        }
    }
}

/// 解码字节流。优先识别 BOM；无 BOM 时先尝试严格 UTF-8，失败再做编码探测。
pub fn decode(bytes: &[u8]) -> (String, TextFormat) {
    let (encoding, bom, body) = match Encoding::for_bom(bytes) {
        Some((enc, len)) => (enc, true, &bytes[len..]),
        None => match std::str::from_utf8(bytes) {
            Ok(_) => (UTF_8, false, bytes),
            Err(_) => {
                let mut detector = chardetng::EncodingDetector::new();
                detector.feed(bytes, true);
                (detector.guess(None, true), false, bytes)
            }
        },
    };

    let (text, _) = encoding.decode_without_bom_handling(body);
    let text = text.into_owned();
    let format = TextFormat {
        encoding,
        bom,
        newline: Newline::detect(&text),
        trailing_newline: text.ends_with('\n'),
    };
    (text, format)
}

/// 按 `format` 编码。encoding_rs 不支持编码为 UTF-16，这里单独处理。
pub fn encode(text: &str, format: &TextFormat) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 3);
    let enc = format.encoding;
    if enc == UTF_16LE || enc == UTF_16BE {
        if format.bom {
            out.extend_from_slice(if enc == UTF_16LE { &[0xFF, 0xFE] } else { &[0xFE, 0xFF] });
        }
        for unit in text.encode_utf16() {
            out.extend_from_slice(&if enc == UTF_16LE {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            });
        }
        return out;
    }

    if format.bom && enc == UTF_8 {
        out.extend_from_slice(b"\xEF\xBB\xBF");
    }
    let (bytes, _, _) = enc.encode(text);
    out.extend_from_slice(&bytes);
    out
}

/// 按行拆分，同时兼容 LF / CRLF。
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
}

/// 用 `format` 中的换行符拼接各行。
pub(crate) fn join_lines<I, S>(lines: I, format: &TextFormat) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let nl = format.newline.as_str();
    let mut out = String::new();
    let mut first = true;
    for line in lines {
        if !first {
            out.push_str(nl);
        }
        first = false;
        out.push_str(line.as_ref());
    }
    if format.trailing_newline && !first {
        out.push_str(nl);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_bom_crlf_roundtrip() {
        let src = "\u{feff}a\r\nb\r\n".as_bytes();
        let (text, fmt) = decode(src);
        assert_eq!(text, "a\r\nb\r\n");
        assert!(fmt.bom);
        assert_eq!(fmt.newline, Newline::CrLf);
        let rebuilt = join_lines(lines(&text), &fmt);
        assert_eq!(encode(&rebuilt, &fmt), src);
    }

    #[test]
    fn utf16le_roundtrip() {
        let mut src = vec![0xFF, 0xFE];
        for u in "字幕\n".encode_utf16() {
            src.extend_from_slice(&u.to_le_bytes());
        }
        let (text, fmt) = decode(&src);
        assert_eq!(text, "字幕\n");
        assert_eq!(encode(&text, &fmt), src);
    }

    #[test]
    fn gbk_detected() {
        let (bytes, _, _) =
            encoding_rs::GBK.encode("这座都市，有着钢铁与混凝土的躯壳\n这座都市，被电脑与高科技掌控心智\n");
        let (text, fmt) = decode(&bytes);
        assert!(text.starts_with("这座都市"));
        assert_eq!(encode(&text, &fmt), bytes.as_ref());
    }
}
