//! These are the public paths used by the language preference, agenda/todo fields and Start.
use smooth_core::{config::Config, date::Date, i18n, quickadd};

#[test]
fn saved_chinese_aliases_do_not_turn_into_auto_on_upgrade() {
    for (setting, want) in [("zh-CN", "zh-cn"), ("zh", "zh-cn"), ("zh-Hans", "zh-cn"), ("zh-Hant", "zh-tw"), ("zh-TW", "zh-tw"), ("en", "en"), ("pl", "pl"), ("auto", "auto")] {
        let c = Config::parse(&format!("[general]\nlanguage = '{setting}'"));
        assert_eq!(c.general.language, want, "{setting}");
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()).general.language, want);
    }
}

#[test]
fn event_titles_are_original_text_even_with_a_wide_keyboard_and_a_different_ui() {
    i18n::set_language("en");
    i18n::set_typed(&["ja-JP".into(), "zh-CN".into(), "zh-TW".into()]);
    let today = Date::new(2026, 12, 26);
    let page = today.add(3);
    let examples = [
        ("今天１５：００开会：Ａ３", "开会：Ａ３", today, Some(900)),
        ("明天15：00开会：Ａ３", "开会：Ａ３", today.add(1), Some(900)),
        ("明天 １５：００ 开会：Ａ３", "开会：Ａ３", today.add(1), Some(900)),
        ("明天下午３点半开会：Ａ３", "开会：Ａ３", today.add(1), Some(930)),
        ("週一１５：００開會：Ａ３", "開會：Ａ３", today.add(2), Some(900)),
        ("後天下午３點半開會：Ａ３", "開會：Ａ３", today.add(2), Some(930)),
        ("15:00 開會：Ａ３", "開會：Ａ３", page, Some(900)),
        ("预算 ３.１４ 元", "预算 ３.１４ 元", page, None),
        ("版本 ３．１４ 明天", "版本 ３．１４", today.add(1), None),
        ("明天 ３．１４ 发布", "３．１４ 发布", today.add(1), None),
        ("今天的报告：１５", "今天的报告：１５", page, None),
        ("明天２５：００开会", "明天２５：００开会", page, None),
        ("明天１５：００１开会", "明天１５：００１开会", page, None),
        ("明天１５：００ １  Ａ", "１  Ａ", today.add(1), Some(900)),
        ("明日の会議の資料", "明日の会議の資料", page, None),
        ("配置项：Ａ１", "配置项：Ａ１", page, None),
        ("编审　Ａ３", "编审　Ａ３", page, None),
        ("明天１５：００提醒：Ａ１　Ｂ｜表", "提醒：Ａ１　Ｂ｜表", today.add(1), Some(900)),
        ("版本  ３．１４ 今天 上午１０点　新  版", "版本  ３．１４ 新  版", today, Some(600)),
    ];
    for (q, title, day, minutes) in examples {
        let got = quickadd::parse(q, today, page).expect(q);
        assert_eq!((got.title.as_str(), got.day, got.minutes), (title, day, minutes), "{q}");
    }
    i18n::set_typed(&[]);
}

#[test]
fn legacy_ime_timer_command_prefixes_remain_in_start() {
    for (q, secs) in [("计时器０１：３０", 90), ("计时１．５小时", 5400), ("定时器１小时３０分", 5400), ("定时器 10 分钟", 600), ("計時器１小時３０分", 5400), ("25分钟倒计时", 1500)]
    {
        assert_eq!(quickadd::timer(q), Some(secs), "{q}");
    }
    for q in ["计时器设置", "计时器零分钟", "定时器Ａ２", "计时２５小时"] {
        assert_eq!(quickadd::timer(q), None, "{q}");
    }
}
