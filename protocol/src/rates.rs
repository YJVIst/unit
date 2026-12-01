//! Daily billing windows in Hong Kong time (UTC+8), independent of host timezone.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub enabled: bool,
    pub windows: Vec<Window>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub start: String,
    pub end: String,
    pub multiplier_bps: i32,
}
fn minute(s: &str) -> Option<i32> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' || ![b[0], b[1], b[3], b[4]].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let h = i32::from(b[0] - b'0') * 10 + i32::from(b[1] - b'0');
    let m = i32::from(b[3] - b'0') * 10 + i32::from(b[4] - b'0');
    (h < 24 && m < 60).then_some(h * 60 + m)
}
impl Window {
    fn contains(&self, time: i32) -> bool {
        match (minute(&self.start), minute(&self.end)) {
            (Some(a), Some(b)) if a < b => time >= a && time < b,
            (Some(a), Some(b)) if a > b => time >= a || time < b,
            _ => false,
        }
    }
}
impl Schedule {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.windows.len() > 8 || (self.enabled && self.windows.is_empty()) {
            return Err("动态倍率启用时需填写 1 至 8 个时段");
        }
        let mut occupied = [false; 1440];
        for w in &self.windows {
            if minute(&w.start).is_none() || minute(&w.end).is_none() || w.start == w.end {
                return Err("时间须为 HH:mm，开始与结束不能相同；跨午夜请使用较早的结束时间");
            }
            if !(0..=1_000_000).contains(&w.multiplier_bps) {
                return Err("时段倍率必须在 0 到 100 之间");
            }
            for (m, used) in occupied.iter_mut().enumerate() {
                if w.contains(m as i32) {
                    if *used {
                        return Err("动态倍率时段不能重叠");
                    }
                    *used = true;
                }
            }
        }
        Ok(())
    }
    pub fn rate(&self, default: i32, unix_seconds: i64) -> i32 {
        let time = ((unix_seconds.rem_euclid(86400) + 8 * 3600) % 86400 / 60) as i32;
        if self.enabled {
            for w in &self.windows {
                if w.contains(time) {
                    return w.multiplier_bps;
                }
            }
        }
        default
    }
    pub fn rates(&self, default: i32) -> Vec<i32> {
        let mut result = vec![default];
        if self.enabled {
            result.extend(self.windows.iter().map(|w| w.multiplier_bps));
        }
        result.sort_unstable();
        result.dedup();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window(start: &str, end: &str, rate: i32) -> Window {
        Window {
            start: start.into(),
            end: end.into(),
            multiplier_bps: rate,
        }
    }
    #[test]
    fn midnight_boundaries_and_default() {
        let s = Schedule {
            enabled: true,
            windows: vec![window("22:00", "06:00", 5000), window("06:00", "08:00", 0)],
        };
        assert!(s.validate().is_ok());
        let at = |h: i64, m: i64| (h * 3600 + m * 60) - 8 * 3600;
        for (h, m, rate) in [
            (21, 59, 10000),
            (22, 0, 5000),
            (0, 0, 5000),
            (5, 59, 5000),
            (6, 0, 0),
            (8, 0, 10000),
        ] {
            assert_eq!(s.rate(10000, at(h, m)), rate);
        }
        let mut off = s.clone();
        off.enabled = false;
        assert_eq!(off.rate(10000, at(23, 0)), 10000);
        assert_eq!(s.rates(10000), vec![0, 5000, 10000]);
    }
    #[test]
    fn rejects_overlap_invalid_times_and_excess() {
        for windows in [
            vec![window("22:00", "06:00", 1), window("05:59", "08:00", 2)],
            vec![window("00:00", "00:00", 1)],
            vec![window("24:00", "01:00", 1)],
            vec![window("1:00", "02:00", 1)],
            vec![window("00:00", "01:00", -1)],
            vec![window("00:00", "01:00", 1000001)],
            vec![],
            vec![window("00:00", "01:00", 1); 9],
        ] {
            assert!(
                Schedule {
                    enabled: true,
                    windows
                }
                .validate()
                .is_err()
            );
        }
    }
}
