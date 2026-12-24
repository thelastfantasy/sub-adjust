use std::fmt;
use std::str::FromStr;

use crate::Error;

/// 字幕时间点，内部统一以毫秒存储。
///
/// ASS/SSA 的精度为厘秒，SRT 为毫秒；两者的差异只体现在格式化时，
/// 计算过程中不丢失精度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(i64);

impl Timestamp {
    pub const ZERO: Self = Self(0);

    pub const fn from_millis(ms: i64) -> Self {
        Self(ms)
    }

    pub const fn as_millis(self) -> i64 {
        self.0
    }

    /// 平移，结果不早于 0。
    pub fn shift(self, offset_ms: i64) -> Self {
        Self(self.0.saturating_add(offset_ms).max(0))
    }

    /// 按比例缩放，四舍五入到毫秒。
    pub fn scale(self, ratio: f64) -> Self {
        Self(((self.0 as f64) * ratio).round().max(0.0) as i64)
    }

    /// 帧率转换：在 `source_fps` 下位于某一帧的时间点，换算为 `target_fps` 下同一帧的时间点。
    pub fn rescale(self, source_fps: f64, target_fps: f64) -> Self {
        self.scale(source_fps / target_fps)
    }

    /// 解析 `h:mm:ss.cc` / `hh:mm:ss,mmm` 等形式。
    ///
    /// 小数部分可用 `.` 或 `,` 分隔，位数为 0~3 位（按小数理解，`.5` = 500ms）。
    pub fn parse(s: &str) -> Result<Self, Error> {
        let invalid = || Error::InvalidTimestamp(s.to_owned());
        let s = s.trim();
        let (hms, frac) = match s.find(['.', ',']) {
            Some(i) => (&s[..i], &s[i + 1..]),
            None => (s, ""),
        };

        let mut parts = hms.split(':');
        let (h, m, sec) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(h), Some(m), Some(sec), None) => (h, m, sec),
            _ => return Err(invalid()),
        };
        let num = |p: &str| -> Result<i64, Error> {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid());
            }
            p.parse().map_err(|_| invalid())
        };
        let (h, m, sec) = (num(h)?, num(m)?, num(sec)?);

        let frac_ms = match frac.len() {
            0 => 0,
            1..=3 => num(frac)? * 10_i64.pow(3 - frac.len() as u32),
            _ => return Err(invalid()),
        };

        Ok(Self(((h * 60 + m) * 60 + sec) * 1000 + frac_ms))
    }

    /// ASS/SSA 格式：`h:mm:ss.cc`，四舍五入到厘秒。
    pub fn to_ass(self) -> String {
        let cs = (self.0.max(0) + 5) / 10;
        let (h, rem) = (cs / 360_000, cs % 360_000);
        let (m, rem) = (rem / 6000, rem % 6000);
        let (s, cs) = (rem / 100, rem % 100);
        format!("{h}:{m:02}:{s:02}.{cs:02}")
    }

    /// SRT 格式：`hh:mm:ss,mmm`。
    pub fn to_srt(self) -> String {
        let ms = self.0.max(0);
        let (h, rem) = (ms / 3_600_000, ms % 3_600_000);
        let (m, rem) = (rem / 60_000, rem % 60_000);
        let (s, ms) = (rem / 1000, rem % 1000);
        format!("{h:02}:{m:02}:{s:02},{ms:03}")
    }
}

impl FromStr for Timestamp {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_srt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_formats() {
        assert_eq!(Timestamp::parse("0:00:36.50").unwrap().as_millis(), 36_500);
        assert_eq!(Timestamp::parse("00:00:24,500").unwrap().as_millis(), 24_500);
        assert_eq!(Timestamp::parse("01:02:03,4").unwrap().as_millis(), 3_723_400);
        assert_eq!(Timestamp::parse("1:02:03.45").unwrap().as_millis(), 3_723_450);
        assert_eq!(Timestamp::parse("1:02:03").unwrap().as_millis(), 3_723_000);
        assert_eq!(Timestamp::parse(" 0:00:01.00\r").unwrap().as_millis(), 1000);
    }

    #[test]
    fn parse_rejects_garbage() {
        for s in ["", "1:2", "a:00:00.00", "0:00:00.1234", "0:00:00.-1", "1:2:3:4"] {
            assert!(Timestamp::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn format() {
        let t = Timestamp::from_millis(3_723_456);
        assert_eq!(t.to_ass(), "1:02:03.46");
        assert_eq!(t.to_srt(), "01:02:03,456");
        assert_eq!(Timestamp::from_millis(-5).to_ass(), "0:00:00.00");
        assert_eq!(Timestamp::from_millis(59_995).to_ass(), "0:01:00.00");
    }

    #[test]
    fn rescale() {
        // 25fps 下第 600 帧（24s）在 50fps 下为 12s
        assert_eq!(Timestamp::from_millis(24_000).rescale(25.0, 50.0).as_millis(), 12_000);
        assert_eq!(Timestamp::from_millis(25_000).rescale(23.976, 25.0).as_millis(), 23_976);
    }

    #[test]
    fn shift_clamps_at_zero() {
        assert_eq!(Timestamp::from_millis(1000).shift(-2500), Timestamp::ZERO);
        assert_eq!(Timestamp::from_millis(1000).shift(10_500).as_millis(), 11_500);
    }
}
