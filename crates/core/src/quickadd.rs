//! "Dentist tomorrow 3pm" / "Dentysta jutro 15:30" → a title, a day and maybe a time.
use crate::date::Date;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub day: Date,
    /// Minutes after midnight. `None` means a thing to do, not an appointment.
    pub minutes: Option<i64>,
}

const DAYS: [&[&str]; 7] = [
    &["monday", "mon", "poniedziałek", "poniedzialek", "pon", "周一", "星期一"],
    &["tuesday", "tue", "wtorek", "wt", "周二", "星期二"],
    &["wednesday", "wed", "środa", "środę", "sroda", "srode", "śr", "周三", "星期三"],
    &["thursday", "thu", "czwartek", "czw", "周四", "星期四"],
    &["friday", "fri", "piątek", "piatek", "pt", "周五", "星期五"],
    &["saturday", "sat", "sobota", "sobotę", "sobote", "sob", "周六", "星期六"],
    &["sunday", "sun", "niedziela", "niedzielę", "niedziele", "nd", "周日", "周天", "星期日", "星期天"],
];

// Match the fullwidth numeric forms commonly produced by Chinese IMEs, but only while
// interpreting a clock/duration. The original tokens remain the source of event titles.
fn numeric_char(c: char) -> char {
    match c {
        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
        '：' => ':',
        '．' => '.',
        '，' => ',',
        _ => c,
    }
}

fn numeric_text(s: &str) -> String {
    s.chars().map(numeric_char).flat_map(char::to_lowercase).collect()
}

fn time(tok: &str) -> Option<i64> {
    // In fullwidth input only an explicit colon signals a clock. Keep versions/prices such as
    // “３．１４” in the title; the existing ASCII “12.00” / “3pm” grammar still works.
    if !tok.is_ascii() && !tok.contains([':', '：']) {
        return None;
    }
    let t = numeric_text(tok);
    let (body, pm) = if let Some(b) = t.strip_suffix("pm") {
        (b.to_string(), Some(true))
    } else if let Some(b) = t.strip_suffix("am") {
        (b.to_string(), Some(false))
    } else {
        (t, None)
    };
    let (h, m) = match body.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
        Some(_) => return None,
        None if pm.is_some() => (body.parse().ok()?, 0),
        None => return None,
    };
    let h = match pm {
        Some(p) if (1..=12).contains(&h) => h % 12 + if p { 12 } else { 0 },
        Some(_) => return None,
        None => h,
    };
    ((0..24).contains(&h) && (0..60).contains(&m)).then(|| h * 60 + m)
}

pub fn parse(text: &str, today: Date) -> Option<Entry> {
    parse_on(text, today, today)
}

/// Relative names always refer to today; only an *unnamed* day inherits the selected calendar page.
pub fn parse_on(text: &str, today: Date, selected: Date) -> Option<Entry> {
    let mut day = None;
    let mut minutes = None;
    let mut words: Vec<&str> = Vec::new();
    let toks: Vec<&str> = text.split_whitespace().flat_map(chinese_date_time).filter(|t| !t.is_empty()).collect();
    let mut i = 0;
    while i < toks.len() {
        let raw = toks[i];
        let low = raw.trim_matches([',', ';']).to_lowercase();
        i += 1;
        if minutes.is_none() {
            // "3 pm"
            if let Some(next) = toks.get(i).map(|t| t.to_lowercase()).filter(|t| t == "pm" || t == "am") {
                if let Some(m) = time(&format!("{low}{next}")) {
                    minutes = Some(m);
                    i += 1;
                    drop_joiner(&mut words);
                    continue;
                }
            }
            if let Some(m) = time(&low) {
                minutes = Some(m);
                drop_joiner(&mut words);
                continue;
            }
        }
        if day.is_none() {
            let hit = match low.as_str() {
                "today" | "dzisiaj" | "dziś" | "dzis" | "今天" => Some(today),
                "tomorrow" | "jutro" | "明天" => Some(today.add(1)),
                "pojutrze" | "后天" => Some(today.add(2)),
                _ => DAYS.iter().position(|n| n.contains(&low.as_str())).map(|wd| {
                    let ahead = (wd as i64 - today.weekday() as i64).rem_euclid(7);
                    today.add(if ahead == 0 { 7 } else { ahead })
                }),
            };
            if let Some(d) = hit {
                day = Some(d);
                drop_joiner(&mut words);
                continue;
            }
        }
        words.push(raw);
    }
    let title = words.join(" ").trim_matches([',', ' ']).to_string();
    (!title.is_empty()).then_some(Entry { title, day: day.unwrap_or(selected), minutes })
}

// A date followed by an explicit clock time does not need spaces in Chinese.
fn chinese_date_time(tok: &str) -> [&str; 3] {
    if !tok.starts_with(['今', '明', '后', '星', '周']) {
        return [tok, "", ""];
    }
    const DATES: [&str; 19] = ["今天", "明天", "后天", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日", "星期天", "周一", "周二", "周三", "周四", "周五", "周六", "周日", "周天"];
    for d in DATES {
        if let Some(rest) = tok.strip_prefix(d) {
            let end = rest.find(|c| !matches!(numeric_char(c), '0'..='9' | ':')).unwrap_or(rest.len());
            if time(&rest[..end]).is_some() {
                return [d, &rest[..end], &rest[end..]];
            }
        }
    }
    [tok, "", ""]
}

fn drop_joiner(words: &mut Vec<&str>) {
    if words.last().is_some_and(|w| ["at", "on", "o", "w", "we", "na", "@"].contains(&w.to_lowercase().as_str())) {
        words.pop();
    }
}

/// The timer command in Start. Chinese words may be written without a following space.
pub fn timer_command(query: &str) -> Option<i64> {
    let q = query.trim();
    if let Some((word, rest)) = q.split_once(char::is_whitespace) {
        if word.eq_ignore_ascii_case("timer") || word.eq_ignore_ascii_case("minutnik") {
            return duration(rest);
        }
    }
    for word in ["计时器", "定时器", "计时"] {
        if let Some(rest) = q.strip_prefix(word) {
            if rest.trim_start().starts_with(|c| numeric_char(c).is_ascii_digit()) {
                return duration(rest);
            }
        }
    }
    None
}

/// `25`, `10m`, `1h 30m`, `90s`, `1:30` → seconds.
pub fn duration(text: &str) -> Option<i64> {
    let t = numeric_text(text.trim());
    if let Ok(m) = t.parse::<i64>() {
        return (1..=1440).contains(&m).then(|| m * 60);
    }
    if let Some((m, s)) = t.split_once(':') {
        let v = m.trim().parse::<i64>().ok()?.checked_mul(60)?.checked_add(s.trim().parse().ok()?)?;
        return (v > 0 && v <= DAY_MAX).then_some(v);
    }
    let (mut total, mut num) = (0i64, String::new());
    let mut unit = String::new();
    let mut flush = |num: &mut String, unit: &mut String| -> Option<()> {
        if num.is_empty() && unit.is_empty() {
            return Some(());
        }
        let k = match unit.as_str() {
            "h" | "hr" | "hour" | "hours" | "godz" | "g" | "小时" | "时" => 3600,
            "m" | "min" | "mins" | "minutes" | "minut" | "分钟" | "分" => 60,
            "s" | "sec" | "secs" | "sek" | "秒" | "秒钟" => 1,
            _ => return None,
        };
        let secs = (num.replace(',', ".").parse::<f64>().ok()? * k as f64).round();
        if !(0.0..=DAY_MAX as f64).contains(&secs) {
            return None;
        }
        total = total.checked_add(secs as i64)?;
        num.clear();
        unit.clear();
        Some(())
    };
    for c in t.chars() {
        if c.is_ascii_digit() {
            if !unit.is_empty() {
                flush(&mut num, &mut unit)?;
            }
            num.push(c);
        } else if matches!(c, '.' | ',') && !num.is_empty() && unit.is_empty() {
            // "1.5h", or "2,5 min" the way it is written in Polish.
            num.push(c);
        } else if c.is_alphabetic() {
            unit.push(c);
        }
    }
    flush(&mut num, &mut unit)?;
    (total > 0 && total <= DAY_MAX).then_some(total)
}
const DAY_MAX: i64 = 86_400;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn understands() {
        let t = Date::new(2026, 12, 24); // Thursday
        let p = |s: &str| parse(s, t).map(|e| (e.title, e.day, e.minutes));
        assert_eq!(p("Dentist 3pm"), Some(("Dentist".into(), t, Some(900))));
        assert_eq!(p("Dentist at 3 pm tomorrow"), Some(("Dentist".into(), t.add(1), Some(900))));
        assert_eq!(p("Dentysta jutro o 15:30"), Some(("Dentysta".into(), t.add(1), Some(930))));
        assert_eq!(p("Call Sam on Friday"), Some(("Call Sam".into(), t.add(1), None)));
        assert_eq!(p("Obiad w czwartek 12.00"), Some(("Obiad".into(), t.add(7), Some(720))));
        assert_eq!(p("明天 15:00 看牙医"), Some(("看牙医".into(), t.add(1), Some(900))));
        assert_eq!(p("明天15:00看牙医"), Some(("看牙医".into(), t.add(1), Some(900))));
        assert_eq!(p("周五15:30开会"), Some(("开会".into(), t.add(1), Some(930))));
        assert_eq!(p("午餐 13:00"), Some(("午餐".into(), t, Some(780))));
        assert_eq!(p("今天的报告"), Some(("今天的报告".into(), t, None)));
        assert_eq!(p("明天25:00开会"), Some(("明天25:00开会".into(), t, None)));
        assert_eq!(p("Buy 2 tickets"), Some(("Buy 2 tickets".into(), t, None)));
        assert_eq!(p("15:00"), None);
        assert_eq!(p("  "), None);
    }
    #[test]
    fn timer_commands_in_all_languages() {
        for q in ["timer 10", "Timer 10", "minutnik 10", "计时 10", "计时器10分钟", "定时器 10 分钟"] {
            assert_eq!(timer_command(q), Some(600), "{q}");
        }
        for q in ["计时器", "计时器设置", "timer10", "minutnik", "计时 0"] {
            assert_eq!(timer_command(q), None, "{q}");
        }
    }

    #[test]
    fn fullwidth_ime_time_is_parsed_without_normalizing_the_title() {
        let today = Date::new(2026, 12, 26);
        for q in ["明天15：00开会：Ａ３", "明天１５：００开会：Ａ３", "明天 １５：００ 开会：Ａ３", "明天 15:00 开会：Ａ３"] {
            assert_eq!(parse(q, today), Some(Entry { day: today.add(1), minutes: Some(900), title: "开会：Ａ３".into() }), "{q}");
        }
        for title in ["配置项：Ａ１", "明天２５：００开会", "今天的报告：１５", "版本 ３．１４ 发布", "预算 ３.１４ 元"] {
            assert_eq!(parse(title, today), Some(Entry { day: today, minutes: None, title: title.into() }));
        }
    }
    #[test]
    fn fullwidth_ime_timer_duration() {
        for (q, secs) in [("计时 1：30", 90), ("计时器０１：３０", 90), ("计时 １０ 分钟", 600), ("定时器１小时３０分", 5400), ("计时１．５小时", 5400)] {
            assert_eq!(timer_command(q), Some(secs), "{q}");
        }
        assert_eq!(duration("０１：３０"), Some(90)); // The timer panel uses duration directly.
        for q in ["计时器设置", "计时器零分钟", "定时器Ａ２", "计时 ２５小时"] {
            assert_eq!(timer_command(q), None, "{q}");
        }
    }
    #[test]
    fn naming_today_on_another_calendar_page() {
        let today = Date::new(2026, 12, 26);
        let page = today.add(2);
        let parse_page = |q| parse_on(q, today, page).unwrap().day;
        for q in ["今天15:00开会", "call today at 15:00", "obiad dziś 15:00"] {
            assert_eq!(parse_page(q), today, "{q}");
        }
        assert_eq!(parse_page("15:00 开会"), page);
        assert_eq!(parse_page("明天15:00开会"), today.add(1));
    }
    #[test]
    fn durations() {
        for (s, v) in [
            ("25", 1500),
            ("10m", 600),
            ("1h 30m", 5400),
            ("1h30", 0),
            ("90s", 90),
            ("1:30", 90),
            ("5 min", 300),
            ("0", 0),
            ("abc", 0),
            ("99999999999999999999h", 0),
            ("1.5h", 5400),
            ("2,5 min", 150),
            ("1小时30分钟", 5400),
            ("90秒", 90),
            ("5 分钟", 300),
            ("1.5小时", 5400),
            ("2,5 分钟", 150),
            ("0分钟", 0),
            ("99999小时", 0),
            ("0.5 h 10m", 2400),
            ("1..5h", 0),
            ("1.5", 0),
        ] {
            assert_eq!(duration(s).unwrap_or(0), v, "{s}");
        }
    }
}
