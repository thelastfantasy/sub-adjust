//! 字幕筛选器。
//!
//! [`Filter`] 作用于 `&dyn Event`，因此同一个筛选器可用于任何格式。
//! 基础筛选器可通过 [`FilterExt`] 的 `and` / `or` / `not` 组合，闭包也可直接作为筛选器。
//!
//! 对于不支持图层或样式的格式（如 SRT），[`layers`] 与 [`styles`] 不做限制。

use crate::Timestamp;
use crate::event::Event;

pub trait Filter {
    fn matches(&self, event: &dyn Event) -> bool;
}

impl<F: Fn(&dyn Event) -> bool> Filter for F {
    fn matches(&self, event: &dyn Event) -> bool {
        self(event)
    }
}

pub trait FilterExt: Filter + Sized {
    fn and<B: Filter>(self, other: B) -> And<Self, B> {
        And(self, other)
    }

    fn or<B: Filter>(self, other: B) -> Or<Self, B> {
        Or(self, other)
    }

    fn not(self) -> Not<Self> {
        Not(self)
    }
}

impl<T: Filter> FilterExt for T {}

pub struct And<A, B>(pub A, pub B);
pub struct Or<A, B>(pub A, pub B);
pub struct Not<A>(pub A);

impl<A: Filter, B: Filter> Filter for And<A, B> {
    fn matches(&self, e: &dyn Event) -> bool {
        self.0.matches(e) && self.1.matches(e)
    }
}

impl<A: Filter, B: Filter> Filter for Or<A, B> {
    fn matches(&self, e: &dyn Event) -> bool {
        self.0.matches(e) || self.1.matches(e)
    }
}

impl<A: Filter> Filter for Not<A> {
    fn matches(&self, e: &dyn Event) -> bool {
        !self.0.matches(e)
    }
}

/// 匹配所有字幕。
#[derive(Debug, Clone, Copy, Default)]
pub struct All;

impl Filter for All {
    fn matches(&self, _: &dyn Event) -> bool {
        true
    }
}

pub fn all() -> All {
    All
}

/// 图层在列表中；列表为空时匹配所有。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layers(pub Vec<i64>);

impl Layers {
    /// 解析 `"0,1,2"` 形式的图层列表；空串或 `all` 表示全部。
    pub fn parse(s: &str) -> Result<Self, std::num::ParseIntError> {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("all") {
            return Ok(Self::default());
        }
        s.split([',', '，', ' '])
            .filter(|p| !p.trim().is_empty())
            .map(|p| p.trim().parse())
            .collect::<Result<_, _>>()
            .map(Self)
    }
}

impl Filter for Layers {
    fn matches(&self, e: &dyn Event) -> bool {
        self.0.is_empty() || e.layer().is_none_or(|l| self.0.contains(&l))
    }
}

pub fn layers(layers: impl IntoIterator<Item = i64>) -> Layers {
    Layers(layers.into_iter().collect())
}

/// 样式名在列表中（不区分大小写）；列表为空时匹配所有。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Styles(pub Vec<String>);

impl Filter for Styles {
    fn matches(&self, e: &dyn Event) -> bool {
        self.0.is_empty()
            || e.style()
                .is_none_or(|s| self.0.iter().any(|w| w.eq_ignore_ascii_case(s)))
    }
}

pub fn styles<S: Into<String>>(names: impl IntoIterator<Item = S>) -> Styles {
    Styles(names.into_iter().map(Into::into).collect())
}

/// 说话人在列表中（不区分大小写）；列表为空时匹配所有。不支持说话人的格式不做限制。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Actors(pub Vec<String>);

impl Filter for Actors {
    fn matches(&self, e: &dyn Event) -> bool {
        self.0.is_empty()
            || e.actor()
                .is_none_or(|a| self.0.iter().any(|w| w.eq_ignore_ascii_case(a)))
    }
}

pub fn actors<S: Into<String>>(names: impl IntoIterator<Item = S>) -> Actors {
    Actors(names.into_iter().map(Into::into).collect())
}

/// 显示时段与 `[start, end)` 有重叠。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    pub start: Timestamp,
    pub end: Timestamp,
}

impl Filter for TimeRange {
    fn matches(&self, e: &dyn Event) -> bool {
        e.start() < self.end && e.end() > self.start
    }
}

pub fn time_range(start: Timestamp, end: Timestamp) -> TimeRange {
    TimeRange { start, end }
}

/// 在时间点 `t` 正在显示（`start <= t < end`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveAt(pub Timestamp);

impl Filter for ActiveAt {
    fn matches(&self, e: &dyn Event) -> bool {
        e.start() <= self.0 && self.0 < e.end()
    }
}

pub fn active_at(t: Timestamp) -> ActiveAt {
    ActiveAt(t)
}

/// 纯文本（去掉标签后）包含指定内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextContains(pub String);

impl Filter for TextContains {
    fn matches(&self, e: &dyn Event) -> bool {
        e.text().plain().contains(&self.0)
    }
}

pub fn text_contains(s: impl Into<String>) -> TextContains {
    TextContains(s.into())
}

/// 不是注释。
#[derive(Debug, Clone, Copy, Default)]
pub struct NotComment;

impl Filter for NotComment {
    fn matches(&self, e: &dyn Event) -> bool {
        !e.is_comment()
    }
}

pub fn not_comment() -> NotComment {
    NotComment
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Timestamp;
    use crate::markup::RichText;

    struct Fake {
        layer: Option<i64>,
        style: Option<&'static str>,
        comment: bool,
    }

    impl Event for Fake {
        fn start(&self) -> Timestamp {
            Timestamp::ZERO
        }
        fn end(&self) -> Timestamp {
            Timestamp::ZERO
        }
        fn set_start(&mut self, _: Timestamp) {}
        fn set_end(&mut self, _: Timestamp) {}
        fn text(&self) -> RichText {
            RichText::default()
        }
        fn set_text(&mut self, _: &RichText) {}
        fn layer(&self) -> Option<i64> {
            self.layer
        }
        fn style(&self) -> Option<&str> {
            self.style
        }
        fn is_comment(&self) -> bool {
            self.comment
        }
    }

    const fn ev(layer: Option<i64>, style: Option<&'static str>, comment: bool) -> Fake {
        Fake { layer, style, comment }
    }

    #[test]
    fn combinators() {
        let f = layers([1, 2]).and(styles(["Sign"])).and(not_comment());
        assert!(f.matches(&ev(Some(1), Some("sign"), false)));
        assert!(!f.matches(&ev(Some(0), Some("Sign"), false)));
        assert!(!f.matches(&ev(Some(1), Some("Default"), false)));
        assert!(!f.matches(&ev(Some(1), Some("Sign"), true)));

        let g = layers([0]).or(|e: &dyn Event| e.style() == Some("OP")).not();
        assert!(g.matches(&ev(Some(3), Some("ED"), false)));
        assert!(!g.matches(&ev(Some(3), Some("OP"), false)));
    }

    #[test]
    fn formats_without_layers_are_not_excluded() {
        assert!(layers([1]).matches(&ev(None, None, false)));
        assert!(styles(["A"]).matches(&ev(None, None, false)));
    }

    #[test]
    fn parse_layers() {
        assert_eq!(Layers::parse("all").unwrap(), Layers::default());
        assert_eq!(Layers::parse(" 0, 1，2 ").unwrap(), layers([0, 1, 2]));
        assert!(Layers::parse("a").is_err());
    }
}
