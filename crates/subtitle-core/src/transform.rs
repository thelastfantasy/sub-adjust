//! 时间轴变换。
//!
//! 变换只描述"一个时间点如何映射到另一个时间点"，与字幕格式无关；
//! 由 [`crate::Document::retime`] 负责应用到具体文档上。

use crate::Timestamp;

pub trait Transform {
    fn apply(&self, t: Timestamp) -> Timestamp;
}

impl<F: Fn(Timestamp) -> Timestamp> Transform for F {
    fn apply(&self, t: Timestamp) -> Timestamp {
        self(t)
    }
}

pub trait TransformExt: Transform + Sized {
    /// 先应用 `self`，再应用 `next`。
    fn then<B: Transform>(self, next: B) -> Chain<Self, B> {
        Chain(self, next)
    }
}

impl<T: Transform> TransformExt for T {}

/// 整体平移；正数延后，负数提前，结果不早于 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shift(pub i64);

impl Shift {
    /// 以毫秒为单位构造；正数延后，负数提前。
    pub const fn from_millis(ms: i64) -> Self {
        Self(ms)
    }

    /// 以秒为单位构造，支持小数，四舍五入到毫秒。
    pub fn from_secs(secs: f64) -> Self {
        Self((secs * 1000.0).round() as i64)
    }
}

impl Transform for Shift {
    fn apply(&self, t: Timestamp) -> Timestamp {
        t.shift(self.0)
    }
}

/// 帧率转换：源视频帧率 → 目标视频帧率。
///
/// 同一帧序号在两种帧率下的时间点之比为 `source / target`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rescale {
    pub source_fps: f64,
    pub target_fps: f64,
}

impl Rescale {
    pub const fn new(source_fps: f64, target_fps: f64) -> Self {
        Self { source_fps, target_fps }
    }
}

impl Transform for Rescale {
    fn apply(&self, t: Timestamp) -> Timestamp {
        t.rescale(self.source_fps, self.target_fps)
    }
}

/// 依次应用两个变换。
#[derive(Debug, Clone, Copy)]
pub struct Chain<A, B>(pub A, pub B);

impl<A: Transform, B: Transform> Transform for Chain<A, B> {
    fn apply(&self, t: Timestamp) -> Timestamp {
        self.1.apply(self.0.apply(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescale() {
        let r = Rescale {
            source_fps: 23.976,
            target_fps: 25.0,
        };
        assert_eq!(r.apply(Timestamp::from_millis(25_000)).as_millis(), 23_976);
    }

    #[test]
    fn chain() {
        let t = Shift(1000).then(Shift(-3000)).apply(Timestamp::from_millis(1500));
        assert_eq!(t, Timestamp::ZERO);
        let double = |t: Timestamp| Timestamp::from_millis(t.as_millis() * 2);
        assert_eq!(
            Shift(500).then(double).apply(Timestamp::from_millis(1000)).as_millis(),
            3000
        );
    }
}
