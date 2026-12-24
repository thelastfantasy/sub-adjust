//! 增删查改 API 的完整测试：ASS / SSA、SRT 以及不区分格式的 Subtitle。

use subtitle_core::filter::{self, FilterExt as _};
use subtitle_core::{
    AssDocument, Document, Event, Format, RichText, Shift, SrtDocument, Subtitle, TextFormat, Timestamp,
};

fn t(ms: i64) -> Timestamp {
    Timestamp::from_millis(ms)
}

fn text(s: &str) -> RichText {
    RichText::parse_ass(s)
}

fn plain<D: Document>(doc: &D) -> Vec<String> {
    doc.events().map(|e| e.text().plain()).collect()
}

const ASS: &str = "\
[Script Info]
Title: test

[V4+ Styles]
Format: Name, Fontname, Fontsize
Style: Sign,Arial,30
Style: MainDefault,Arial,48

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.00,0:00:02.00,MainDefault,Alice,0,0,0,,a
; 事件之间的注释行
Comment: 0,0:00:03.00,0:00:04.00,Sign,,0,0,0,,note
Dialogue: 1,0:00:05.00,0:00:06.00,MainDefault,Bob,0,0,0,fade,b
";

fn ass() -> AssDocument {
    AssDocument::parse(ASS, TextFormat::default()).unwrap()
}

// ---------------------------------------------------------------- ASS：增

#[test]
fn ass_new_event_uses_document_format_and_style() {
    let doc = ass();
    let ev = doc.new_event(t(7000), t(8000), &text("{\\i1}新{\\i0}"));
    assert_eq!(ev.style(), Some("MainDefault"), "优先选名称含 default 的样式");
    assert_eq!(ev.layer(), Some(0));
    assert!(!ev.is_comment());
    assert_eq!(ev.raw_text(), "{\\i1}新{\\i0}");
    assert_eq!(ev.record().format(), doc.events().next().unwrap().record().format());
}

#[test]
fn ass_insert_positions() {
    let mut doc = ass();
    let first = doc.new_event(t(0), t(500), &text("first"));
    doc.insert(0, first);
    let mid = doc.new_event(t(2500), t(2600), &text("mid"));
    doc.insert(2, mid); // 插到 note（第 3 条）之前
    let last = doc.new_event(t(9000), t(9500), &text("last"));
    doc.insert(100, last); // 超出条数：追加到最后
    assert_eq!(plain(&doc), ["first", "a", "mid", "note", "b", "last"]);
    // 事件之间的注释行保持在 a 与 note 之间
    let out = doc.to_text();
    let a = out.find(",a\n").unwrap();
    let comment = out.find("; 事件之间的注释行").unwrap();
    let note = out.find(",note\n").unwrap();
    assert!(a < comment && comment < note, "{out}");
}

#[test]
fn ass_push_and_create_events_section() {
    // 没有 [Events] 节：push 时新建（与前文空一行），并写入默认 Format
    let mut doc = AssDocument::parse("[Script Info]\nTitle: x\n", TextFormat::default()).unwrap();
    assert!(doc.is_empty());
    let ev = doc.new_event(t(1000), t(2000), &text("hi"));
    doc.push(ev);
    assert_eq!(
        doc.to_text(),
        "[Script Info]\nTitle: x\n\n[Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
         Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,hi\n"
    );

    // 有 Format 但还没有事件：插在 Format 之后、节末空行之前
    let src = "[Events]\nFormat: Layer, Start, End, Text\n\n[Fonts]\n";
    let mut doc = AssDocument::parse(src, TextFormat::default()).unwrap();
    let ev = doc.new_event(t(0), t(1000), &text("x"));
    doc.insert(0, ev);
    assert_eq!(
        doc.to_text(),
        "[Events]\nFormat: Layer, Start, End, Text\nDialogue: 0,0:00:00.00,0:00:01.00,x\n\n[Fonts]\n"
    );
}

// ---------------------------------------------------------------- ASS：查

#[test]
fn ass_queries() {
    let mut doc = ass();
    assert_eq!(doc.len(), 3);
    assert_eq!(doc.event(1).unwrap().text().plain(), "note");
    assert!(doc.event(3).is_none());

    let bob = filter::actors(["bob"]);
    assert_eq!(doc.find(&bob).unwrap().text().plain(), "b");
    assert_eq!(doc.position(&bob), Some(2));
    assert_eq!(doc.positions(&filter::not_comment()), [0, 2]);
    assert!(doc.find(&filter::actors(["nobody"])).is_none());

    let ev = doc.event(2).unwrap();
    assert_eq!(
        (ev.actor(), ev.effect(), ev.field("marginl")),
        (Some("Bob"), Some("fade"), Some("0"))
    );
    assert_eq!(ev.field("NoSuchField"), None);

    doc.find_mut(&bob).unwrap().shift(Shift::from_millis(250));
    assert_eq!(doc.event(2).unwrap().start(), t(5250));
}

// ---------------------------------------------------------------- ASS：改

#[test]
fn ass_setters() {
    let mut doc = ass();
    let ev = doc.event_mut(0).unwrap();
    assert!(ev.set_style("Sign"));
    assert!(ev.set_layer(3));
    assert!(ev.set_actor("Carol"));
    assert!(ev.set_effect("Banner;10"));
    assert!(ev.set_field("MarginV", "20"));
    assert!(ev.set_comment(true));
    assert!(ev.set_field("Text", "带,逗号的文本"), "最后一个字段可以含逗号");
    assert!(
        doc.to_text()
            .contains("Comment: 3,0:00:01.00,0:00:02.00,Sign,Carol,0,0,20,Banner;10,带,逗号的文本\n")
    );

    let ev = doc.event_mut(0).unwrap();
    assert!(ev.set_comment(false));
    assert!(!ev.is_comment());
}

#[test]
fn ass_setters_reject_invalid_values() {
    let mut doc = ass();
    let before = doc.to_text();
    let ev = doc.event_mut(0).unwrap();
    assert!(!ev.set_style("A,B"), "非最后字段不能含逗号");
    assert!(!ev.set_actor("a\nb"), "不能含换行");
    assert!(!ev.set_field("Start", "not a time"));
    assert!(!ev.set_field("Unknown", "x"));
    assert_eq!(doc.to_text(), before, "失败的 setter 不做任何修改");
}

#[test]
fn ass_set_time_field_syncs_timestamp() {
    let mut doc = ass();
    let ev = doc.event_mut(0).unwrap();
    assert!(ev.set_field("Start", "0:00:00.50"));
    assert_eq!(ev.start(), t(500));
    assert!(ev.set_field("end", "0:00:03.25"));
    assert_eq!(ev.end(), t(3250));
    assert!(doc.to_text().contains("Dialogue: 0,0:00:00.50,0:00:03.25,MainDefault"));
}

#[test]
fn ssa_layer_and_non_dialogue_kinds() {
    let src = "[Script Info]\n[Events]\nFormat: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
               Dialogue: Marked=0,0:00:01.00,0:00:02.00,Default,,0000,0000,0000,,x\n\
               Picture: Marked=0,0:00:01.00,0:00:02.00,Default,,0000,0000,0000,,logo.bmp\n";
    let mut doc = AssDocument::parse(src, TextFormat::default()).unwrap();
    assert!(doc.event_mut(0).unwrap().set_layer(2));
    assert_eq!(doc.event(0).unwrap().layer(), Some(2));
    assert!(doc.to_text().contains("Dialogue: Marked=2,"));
    assert!(
        !doc.event_mut(1).unwrap().set_comment(true),
        "Picture 等类型不能改为注释"
    );
}

#[test]
fn ass_sort_by_time_is_stable_and_keeps_other_lines() {
    let mut doc = ass();
    doc.event_mut(2).unwrap().set_start(t(0)); // b 移到最前
    let same = doc.new_event(t(1000), t(2000), &text("a2")); // 与 a 同时，应排在 a 之后
    doc.push(same);
    doc.sort_by_time();
    assert_eq!(plain(&doc), ["b", "a", "a2", "note"]);
    assert!(doc.to_text().contains("; 事件之间的注释行"));
}

// ---------------------------------------------------------------- ASS：删

#[test]
fn ass_remove() {
    let mut doc = ass();
    let removed = doc.remove(1).unwrap();
    assert_eq!(removed.text().plain(), "note");
    assert!(doc.remove(5).is_none());
    assert_eq!(plain(&doc), ["a", "b"]);

    let mut doc = ass();
    assert_eq!(doc.remove_where(&filter::not_comment().not()), 1, "删除所有注释");
    assert_eq!(plain(&doc), ["a", "b"]);

    assert_eq!(doc.clear(), 2);
    assert!(doc.is_empty());
    let out = doc.to_text();
    assert!(
        out.contains("Style: Sign,Arial,30") && out.contains("Format: Layer, Start"),
        "文件头、样式保留"
    );
    assert!(out.contains("; 事件之间的注释行"), "非事件行保留");
}

// ---------------------------------------------------------------- SRT

const SRT: &str = "1\n00:00:01,000 --> 00:00:02,000\na\n\n2\n00:00:03,000 --> 00:00:04,000\nb\n\n";

fn srt() -> SrtDocument {
    SrtDocument::parse(SRT, TextFormat::default()).unwrap()
}

#[test]
fn srt_crud() {
    let mut doc = srt();
    // 增
    let mid = doc.new_event(t(2500), t(2800), &text("mid"));
    doc.insert(1, mid);
    let first = doc.new_event(t(0), t(500), &text("{\\i1}first{\\i0}"));
    doc.insert(0, first);
    let last = doc.new_event(t(9000), t(9500), &text("last"));
    doc.push(last);
    assert_eq!(plain(&doc), ["first", "a", "mid", "b", "last"]);

    // 查
    assert_eq!(doc.len(), 5);
    assert_eq!(doc.position(&filter::text_contains("mid")), Some(2));
    assert_eq!(doc.event(0).unwrap().lines, ["<i>first</i>"]);

    // 改：重新编号
    doc.renumber();
    assert_eq!(
        doc.events().map(|c| c.index.clone().unwrap()).collect::<Vec<_>>(),
        ["1", "2", "3", "4", "5"]
    );

    // 删
    assert_eq!(doc.remove(2).unwrap().text().plain(), "mid");
    assert_eq!(doc.remove_where(&filter::text_contains("first")), 1);
    assert!(doc.remove(9).is_none());
    doc.renumber();
    assert_eq!(
        doc.to_text(),
        "1\n00:00:01,000 --> 00:00:02,000\na\n\n2\n00:00:03,000 --> 00:00:04,000\nb\n\n3\n00:00:09,000 --> 00:00:09,500\nlast\n\n"
    );
    assert_eq!(doc.clear(), 3);
    assert!(doc.is_empty());
}

#[test]
fn srt_unsupported_attributes_are_rejected() {
    let mut doc = srt();
    let before = doc.to_text();
    let cue = doc.event_mut(0).unwrap();
    assert!(!cue.set_style("Default"));
    assert!(!cue.set_layer(1));
    assert!(!cue.set_actor("x"));
    assert!(!cue.set_effect("x"));
    assert!(!cue.set_comment(true));
    assert!(!cue.set_field("Text", "x"));
    assert_eq!((cue.style(), cue.actor(), cue.field("Text")), (None, None, None));
    assert_eq!(doc.to_text(), before);
}

#[test]
fn srt_sort_and_stray_blocks() {
    let src = "header line\n\n1\n00:00:05,000 --> 00:00:06,000\nlate\n\n2\n00:00:01,000 --> 00:00:02,000\nearly\n\n";
    let mut doc = SrtDocument::parse(src, TextFormat::default()).unwrap();
    doc.sort_by_time();
    doc.renumber();
    assert_eq!(
        doc.to_text(),
        "header line\n\n1\n00:00:01,000 --> 00:00:02,000\nearly\n\n2\n00:00:05,000 --> 00:00:06,000\nlate\n\n"
    );
    // 在第 0 条之前插入，杂行仍在最前
    let ev = doc.new_event(t(0), t(100), &text("zero"));
    doc.insert(0, ev);
    assert!(
        doc.to_text()
            .starts_with("header line\n\n00:00:00,000 --> 00:00:00,100\nzero\n")
    );
}

// ---------------------------------------------------------------- Subtitle（不区分格式）

#[test]
fn subtitle_crud_is_format_agnostic() {
    for (src, format) in [(ASS, Format::Ass), (SRT, Format::Srt)] {
        let mut sub = Subtitle::parse(src, format, TextFormat::default()).unwrap();
        let n = sub.len();

        // 增：插入后直接设置属性（SRT 不支持样式，返回 false）
        let ev = sub.insert_new(0, t(0), t(300), &text("开头"));
        assert_eq!(ev.set_style("Sign"), format == Format::Ass);
        sub.push_new(t(10_000), t(11_000), &text("结尾"));
        assert_eq!(sub.len(), n + 2);
        assert_eq!(sub.event(0).unwrap().text().plain(), "开头");
        assert_eq!(sub.event(n + 1).unwrap().text().plain(), "结尾");

        // 查
        let at = filter::active_at(t(5500));
        assert_eq!(
            sub.find(&at).map(|e| e.start()),
            if format == Format::Ass { Some(t(5000)) } else { None }
        );
        assert_eq!(sub.position(&filter::text_contains("结尾")), Some(n + 1));
        assert_eq!(sub.positions(&filter::time_range(t(0), t(2000))), [0, 1]);

        // 改
        sub.find_mut(&filter::text_contains("结尾")).unwrap().set_start(t(0));
        sub.sort_by_time();
        assert_eq!(sub.event(1).unwrap().text().plain(), "结尾");

        // 删
        assert!(sub.remove(0));
        assert!(!sub.remove(100));
        assert_eq!(sub.remove_where(&filter::text_contains("结尾")), 1);
        assert_eq!(sub.len(), n);
        assert_eq!(sub.clear(), n);
        assert!(sub.is_empty());
    }
}

// ---------------------------------------------------------------- 筛选器

#[test]
fn time_and_text_filters() {
    let doc = ass(); // a: 1-2s, note: 3-4s, b: 5-6s
    let starts = |f: &dyn subtitle_core::Filter| doc.select(f).map(|e| e.start().as_millis()).collect::<Vec<_>>();

    // 区间按半开 [start, end) 判断重叠
    assert_eq!(starts(&filter::time_range(t(2000), t(3000))), Vec::<i64>::new());
    assert_eq!(starts(&filter::time_range(t(1999), t(3001))), [1000, 3000]);
    // 时间点：开始时刻算在内，结束时刻不算
    assert_eq!(starts(&filter::active_at(t(1000))), [1000]);
    assert_eq!(starts(&filter::active_at(t(2000))), Vec::<i64>::new());
    // 文本匹配基于去掉标签后的纯文本
    let tagged = AssDocument::parse(
        "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:01.00,0:00:02.00,{\\i1}重{\\i0}要\n",
        TextFormat::default(),
    )
    .unwrap();
    assert!(tagged.find(&filter::text_contains("重要")).is_some());
    // 组合
    let f = filter::actors(["alice", "BOB"]).and(filter::time_range(t(4500), t(9000)));
    assert_eq!(starts(&f), [5000]);
}
