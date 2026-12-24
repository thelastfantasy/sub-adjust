//! 鲁棒性：任意（包括畸形的）输入都不应让解析器崩溃。
//!
//! 用固定种子的伪随机数生成大量由字幕语法相关字符组成的输入，覆盖解析层中的切片与边界处理。

use subtitle_core::markup::RichText;
use subtitle_core::{AssDocument, Document as _, Event as _, SrtDocument, TextFormat, Timestamp};

/// xorshift64，避免引入随机数依赖，并保证每次运行结果一致。
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[(self.next() % items.len() as u64) as usize]
    }
}

const PIECES: &[&str] = &[
    "{",
    "}",
    "\\",
    "\\N",
    "(",
    ")",
    "<",
    ">",
    "</",
    "-->",
    " --> ",
    ":",
    ",",
    ".",
    "=",
    "\"",
    "'",
    "&H",
    "#",
    "\n",
    "\r\n",
    " ",
    "0",
    "1",
    "9",
    "00:00:01,000",
    "0:00:02.00",
    "[Events]",
    "[Script Info]",
    "[V4+ Styles]",
    "Format: Layer, Start, End, Text",
    "Format:",
    "Dialogue: ",
    "Comment: ",
    "Style: ",
    "Marked=",
    "an8",
    "i1",
    "t(",
    "c&H00FF00&",
    "font",
    "color=",
    "<i>",
    "</i>",
    "<font color=\"red\">",
    "</font>",
    "字幕",
    "妖兽都市",
    "😀",
    "\u{feff}",
    "\t",
];

fn random_input(rng: &mut Rng) -> String {
    let len = (rng.next() % 40) as usize;
    (0..len).map(|_| rng.pick(PIECES)).collect()
}

#[test]
fn parsers_never_panic_on_random_input() {
    let mut rng = Rng(0x5eed_1234_abcd_ef01);
    for _ in 0..20_000 {
        let input = random_input(&mut rng);

        let ass_text = RichText::parse_ass(&input);
        let _ = ass_text.to_ass();
        let _ = ass_text.to_srt();
        let srt_text = RichText::parse_srt(&input.lines().collect::<Vec<_>>());
        let _ = srt_text.to_ass();
        let _ = Timestamp::parse(&input);

        if let Ok(doc) = SrtDocument::parse(&input, TextFormat::default()) {
            let _ = doc.to_text();
            for e in doc.events() {
                let _ = e.text();
            }
        }
        if let Ok(doc) = AssDocument::parse(&input, TextFormat::default()) {
            let _ = doc.to_text();
            for e in doc.events() {
                let _ = (e.text(), e.layer(), e.style());
            }
        }
    }
}

#[test]
fn unmodified_srt_and_ass_roundtrip_for_random_documents() {
    // 由合法片段组成的文档：解析后不修改直接写回，应与输入一致
    let mut rng = Rng(42);
    for _ in 0..2_000 {
        let n = 1 + rng.next() % 5;
        let mut srt = String::new();
        let mut ass = String::from("[Script Info]\nTitle: t\n\n[Events]\nFormat: Layer, Start, End, Style, Text\n");
        for i in 0..n {
            let start = rng.next() % 3_600_000;
            let end = start + rng.next() % 10_000;
            let (s, e) = (Timestamp::from_millis(start as i64), Timestamp::from_millis(end as i64));
            let text = rng.pick(&["字幕", "<i>斜体</i>", "{\\an8}上", "a, b", "x --> y"]);
            srt.push_str(&format!("{}\n{} --> {}\n{text}\n\n", i + 1, s.to_srt(), e.to_srt()));
            let ass_text = rng.pick(&["字幕", "{\\i1}斜体{\\i0}", "{\\t(0,500,\\c&H0000FF&)}动画", "a, b\\Nc"]);
            ass.push_str(&format!(
                "Dialogue: {},{},{},Default,{ass_text}\n",
                i % 3,
                s.to_ass(),
                e.to_ass()
            ));
        }
        let doc = SrtDocument::parse(&srt, TextFormat::default()).unwrap();
        assert_eq!(doc.to_text(), srt);
        assert_eq!(doc.events().count() as u64, n);
        let doc = AssDocument::parse(&ass, TextFormat::default()).unwrap();
        assert_eq!(doc.to_text(), ass);
        for e in doc.events() {
            assert_eq!(e.text().to_ass(), e.raw_text(), "富文本解析后再输出应与原文一致");
        }
    }
}
