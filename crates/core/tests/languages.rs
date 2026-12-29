//! The real preference → display-language path. No Windows profile is read; the only file
//! test uses a private temporary settings file, not any actual installation.
use smooth_core::{
    config::{read_language, Config},
    date::{clock, Date},
    i18n,
};

#[test]
fn chinese_scripts_are_distinct_and_display_language_survives_a_restart() {
    for tag in ["zh-Hant", "zh-TW", "zh-HK", "zh-MO", "zH_hAnT_CN", "zh-CHT"] {
        assert_eq!(i18n::detect(tag), "zh-tw", "{tag}");
    }
    for tag in ["zh-CN", "zh-SG", "zh-Hans", "zH_hAnS_TW", "zh-CHS"] {
        assert_eq!(i18n::detect(tag), "zh-cn", "{tag}");
    }
    assert_eq!(i18n::detect("zhx"), "en");
    let cases = [
        ("auto", "zh-Hans", "zh-cn", "蓝牙", "新窗口"),
        ("zh-Hant", "zh-CN", "zh-tw", "藍牙", "新視窗"),
        ("pl", "zh-CN", "pl", "Bluetooth", "Nowe okno"),
        ("en", "zh-TW", "en", "Bluetooth", "New window"),
        ("zh-CN", "en", "zh-cn", "蓝牙", "新窗口"),
        ("unknown", "ja-JP", "ja", "Bluetooth", "新しいウィンドウ"),
    ];
    let d = Date::new(2026, 12, 24);
    for (setting, sys, code, bluetooth, new_window) in cases {
        let c = Config::parse(&format!("[general]\nlanguage = '{setting}'"));
        let saved = Config::parse(&toml::to_string_pretty(&c).unwrap());
        i18n::set_language(i18n::resolve(&saved.general.language, i18n::detect(sys)));
        assert_eq!(i18n::language_code(), code);
        assert_eq!((i18n::tr("Bluetooth"), i18n::tr("New window")), (bluetooth, new_window));
        assert_eq!(i18n::tr("An unknown label"), "An unknown label");
        if matches!(code, "zh-cn" | "zh-tw") {
            assert_eq!(i18n::short_date(d), if code == "zh-cn" { "24日 周四" } else { "24日 週四" });
            assert_eq!([clock(0, false), clock(13 * 60 + 5, false), clock(13 * 60 + 5, true)], ["上午 12:00", "下午 1:05", "13:05"]);
            assert_eq!(i18n::exact(90), "1分 30秒");
            assert_eq!(i18n::tr("option"), if code == "zh-cn" { "选项" } else { "選項" });
            for key in ["Show desktop", "Refresh", "Not now", "Nothing is read", "Playback position", "Previous month", "Next week"] {
                assert_ne!(i18n::tr(key), key, "{key} in {code}");
            }
        }
    }
    i18n::set_language("en");
}

#[test]
fn standalone_language_reads_never_repair_or_create_settings() {
    let dir = std::env::temp_dir().join(format!("smooth-cli-language-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("config.toml");
    assert_eq!(read_language(&path), "auto");
    let source = "[general]\nlanguage = 'zh-CN'\nsize = -1\n";
    let utf16: Vec<_> = [0xff, 0xfe].into_iter().chain(source.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    for (bytes, want) in
        [(source.as_bytes(), "zh-cn"), (utf16.as_slice(), "zh-cn"), (b"[" as &[u8], "auto"), (&[0xff, 0x00, 0xfe], "auto"), (&[0xff, 0xfe, 0x00], "auto"), (&[0xff, 0xfe, 0x00, 0xd8], "auto")]
    {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(read_language(&path), want);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "must not create a backup, repair, or replacement");
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
