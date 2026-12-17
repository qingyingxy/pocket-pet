use chrono::{DateTime, Local};

fn local(created: Option<u64>) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(i64::try_from(created?).ok()?, 0)
        .map(|date| date.with_timezone(&Local))
}

pub fn exact(created: Option<u64>) -> String {
    match local(created) {
        Some(date) => date.format("加入于 %Y/%m/%d %H:%M").to_string(),
        None => "加入时间未记录".into(),
    }
}

pub fn relative(created: Option<u64>, now: u64) -> String {
    let Some(date) = local(created) else {
        return String::new();
    };
    let current = DateTime::from_timestamp(now.min(i64::MAX as u64) as i64, 0)
        .unwrap_or_else(|| date.to_utc())
        .with_timezone(&Local);
    let age = now.saturating_sub(created.unwrap());
    let days = current
        .date_naive()
        .signed_duration_since(date.date_naive())
        .num_days();
    if days == 1 {
        "昨天加入".into()
    } else if days != 0 {
        date.format("%Y/%m/%d 加入").to_string()
    } else if age < 60 {
        "刚刚加入".into()
    } else if age < 3600 {
        format!("{} 分钟前加入", age / 60)
    } else {
        format!("{} 小时前加入", age / 3600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    #[test]
    fn relative_time_and_legacy() {
        let now = Local
            .with_ymd_and_hms(2026, 9, 15, 14, 30, 0)
            .unwrap()
            .timestamp() as u64;
        assert_eq!(exact(None), "加入时间未记录");
        assert_eq!(relative(Some(now - 30), now), "刚刚加入");
        assert_eq!(relative(Some(now - 1200), now), "20 分钟前加入");
        assert_eq!(relative(Some(now - 7200), now), "2 小时前加入");
        assert_eq!(relative(Some(now - 86400), now), "昨天加入");
        assert_eq!(exact(Some(u64::MAX)), "加入时间未记录");
        assert_eq!(exact(Some(now)), "加入于 2026/09/15 14:30");
        assert!(relative(None, now).is_empty());
    }
}
