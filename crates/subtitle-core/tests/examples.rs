//! 用仓库根目录的示例字幕做回归测试。

use std::path::PathBuf;

use subtitle_core::convert::{Converter as _, DEFAULT_TEMPLATE, ToAss};
use subtitle_core::{Document as _, Event as _, Shift, Subtitle, encoding, filter};

fn example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(name)
}

#[test]
fn unmodified_documents_roundtrip_byte_for_byte() {
    for name in [
        "example.ass",
        "example.ssa",
        "example.srt",
        "example.converted.ass",
        "example.aegis-converted.ass",
    ] {
        let path = example(name);
        let original = std::fs::read(&path).unwrap();
        let sub = Subtitle::load(&path).unwrap();
        assert_eq!(encoding::encode(&sub.to_text(), sub.text_format()), original, "{name}");
    }
}

#[test]
fn shift_then_unshift_is_identity() {
    for name in ["example.ass", "example.ssa", "example.srt"] {
        let path = example(name);
        let original = Subtitle::load(&path).unwrap();
        let mut sub = original.clone();
        sub.retime(&Shift(10_500), &filter::all());
        assert_ne!(sub, original);
        sub.retime(&Shift(-10_500), &filter::all());
        assert_eq!(sub, original, "{name}");
    }
}

#[test]
fn converts_example_srt() {
    let Subtitle::Srt(srt) = Subtitle::load(&example("example.srt")).unwrap() else {
        panic!()
    };
    let out = ToAss {
        template: DEFAULT_TEMPLATE,
        filename: "example",
    }
    .convert(&srt)
    .unwrap();
    let Subtitle::Ass(expected) = Subtitle::load(&example("example.converted.ass")).unwrap() else {
        panic!()
    };

    // 与旧版输出比较。旧版把毫秒截断为厘秒，新版四舍五入，因此时间允许 10ms 误差。
    let new: Vec<_> = out.document.events().collect();
    let old: Vec<_> = expected.events().collect();
    assert_eq!(new.len(), old.len());
    for (n, o) in new.iter().zip(&old) {
        assert_eq!(n.raw_text(), o.raw_text());
        assert_eq!(n.style(), o.style());
        for (a, b) in [(n.start(), o.start()), (n.end(), o.end())] {
            let diff = a.as_millis() - b.as_millis();
            assert!((0..=10).contains(&diff), "{:?} vs {:?}", n.raw_text(), o.raw_text());
        }
    }
}
