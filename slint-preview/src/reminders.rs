use chrono::{DateTime, Days, Local, TimeZone, Utc};
use std::time::Duration;
pub const HALF_HOUR: u64 = 30 * 60;
pub fn now() -> u64 {
    Utc::now().timestamp().max(0) as u64
}
pub fn is_due(at: Option<u64>, done: bool, now: u64) -> bool {
    !done && at.is_some_and(|at| at <= now)
}
// Reconcile clock changes/resume every 30s only while future reminders exist.
pub fn next_delay(times: impl Iterator<Item = u64>, now: u64) -> Option<Duration> {
    times
        .filter(|at| *at > now)
        .min()
        .map(|at| Duration::from_secs((at - now).clamp(1, 30)))
}
pub fn later_today(now: DateTime<Local>) -> Option<u64> {
    let today = now.date_naive();
    let evening = Local
        .from_local_datetime(&today.and_hms_opt(21, 0, 0)?)
        .earliest()?;
    let target = if evening > now {
        evening
    } else {
        Local
            .from_local_datetime(&today.checked_add_days(Days::new(1))?.and_hms_opt(9, 0, 0)?)
            .earliest()?
    };
    u64::try_from(target.timestamp()).ok()
}
/// Reject invalid, skipped and ambiguous local times rather than silently shifting a reminder.
pub(super) fn custom_time(date: &str, time: &str, now: u64) -> Result<u64, &'static str> {
    let date = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d")
        .map_err(|_| "请填写有效日期，例如 2027-01-08")?;
    let time = chrono::NaiveTime::parse_from_str(&time.trim().replace('：', ":"), "%H:%M")
        .map_err(|_| "请输入 24 小时制时间，例如 14:30")?;
    let local = Local
        .from_local_datetime(&date.and_time(time))
        .single()
        .ok_or("本地时间不存在或重复，请换一个时间")?;
    u64::try_from(local.timestamp())
        .ok()
        .filter(|&v| v > now)
        .ok_or("请选择当前时间之后的时间")
}

pub fn label(at: Option<u64>, now: u64) -> String {
    let Some(at) = at else {
        return "不提醒".into();
    };
    if at <= now {
        return "到时间了".into();
    }
    let Some(time) = i64::try_from(at)
        .ok()
        .and_then(|t| DateTime::from_timestamp(t, 0))
    else {
        return "提醒时间无效".into();
    };
    let local = time.with_timezone(&Local);
    let today =
        DateTime::from_timestamp(now as i64, 0).map(|t| t.with_timezone(&Local).date_naive());
    let pattern = match today.map(|date| (local.date_naive() - date).num_days()) {
        Some(0) => "今天 %H:%M",
        Some(1) => "明天 %H:%M",
        Some(2..=365) => "%m/%d %H:%M",
        _ => "%Y/%m/%d %H:%M",
    };
    format!("{} 提醒", local.format(pattern))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_local_time_rejects_past_and_malformed_entries() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 31, 22, 30, 0)
            .unwrap()
            .timestamp() as u64;
        let expected = Local
            .with_ymd_and_hms(2027, 1, 1, 9, 15, 0)
            .unwrap()
            .timestamp() as u64;
        assert_eq!(custom_time(" 2027-01-01 ", "09：15", now), Ok(expected));
        assert_eq!(label(Some(expected), now), "明天 09:15 提醒");
        assert_eq!(label(Some(now + 60), now), "今天 22:31 提醒");
        for (date, time) in [
            ("2026-12-31", "22:30"),
            ("2026-02-29", "08:00"),
            ("2027-01-01", "24:00"),
            ("2027-01-01", "12:75"),
            ("", "09:00"),
        ] {
            assert!(custom_time(date, time, now).is_err());
        }
    }
    #[test]
    fn due_and_scheduler_boundaries() {
        assert!(!is_due(None, false, 100));
        assert!(!is_due(Some(100), true, 100));
        assert!(is_due(Some(100), false, 100));
        assert!(is_due(Some(90), false, 100));
        assert!(!is_due(Some(101), false, 100));
        assert_eq!(next_delay([90, 100].into_iter(), 100), None);
        assert_eq!(
            next_delay([101, 200].into_iter(), 100),
            Some(Duration::from_secs(1))
        );
        assert_eq!(
            next_delay([200].into_iter(), 100),
            Some(Duration::from_secs(30))
        );
    }
    #[test]
    fn evening_rolls_to_next_morning_after_21() {
        let early = Local.with_ymd_and_hms(2026, 9, 14, 20, 0, 0).unwrap();
        let late = Local.with_ymd_and_hms(2026, 9, 14, 21, 0, 0).unwrap();
        assert_eq!(
            later_today(early),
            Some(
                Local
                    .with_ymd_and_hms(2026, 9, 14, 21, 0, 0)
                    .unwrap()
                    .timestamp() as u64
            )
        );
        assert_eq!(
            later_today(late),
            Some(
                Local
                    .with_ymd_and_hms(2026, 9, 15, 9, 0, 0)
                    .unwrap()
                    .timestamp() as u64
            )
        );
    }
}
