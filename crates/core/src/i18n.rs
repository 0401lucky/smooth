//! English is the source language; the key is the English text itself.
use crate::date::Date;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Locale {
    #[default]
    En,
    Pl,
    ZhCn,
}

type Catalog = HashMap<&'static str, &'static str>;

fn catalog(source: &'static str, cache: &'static OnceLock<Catalog>) -> &'static Catalog {
    cache.get_or_init(|| source.lines().filter_map(|l| l.split_once(" = ")).collect())
}

impl Locale {
    /// Match the writing system first; a Traditional display language must not select Simplified text.
    pub fn from_tag(tag: &str) -> Self {
        let mut parts = tag.split(['-', '_']);
        let lang = parts.next().unwrap_or("");
        if lang.eq_ignore_ascii_case("pl") {
            return Self::Pl;
        }
        if lang.eq_ignore_ascii_case("zh") {
            let sub = parts.next().unwrap_or("");
            if ["Hans", "CHS", "CN", "SG"].iter().any(|v| sub.eq_ignore_ascii_case(v)) {
                return Self::ZhCn;
            }
        }
        Self::En
    }

    /// Follow the display language, not the format chosen for dates and numbers.
    /// Keep Smooth's existing Polish regional fallback; if Windows cannot name its UI, also try the regional tag.
    pub fn system(display: &str, regional: &str) -> Self {
        if display.is_empty() {
            return Self::from_tag(regional);
        }
        let primary = display.split(['-', '_']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("zh") || primary.eq_ignore_ascii_case("pl") {
            Self::from_tag(display)
        } else if Self::from_tag(regional) == Self::Pl {
            Self::Pl
        } else {
            Self::En
        }
    }

    fn table(self) -> Option<&'static Catalog> {
        static PL: OnceLock<Catalog> = OnceLock::new();
        static ZH: OnceLock<Catalog> = OnceLock::new();
        match self {
            Self::En => None,
            Self::Pl => Some(catalog(include_str!("pl.txt"), &PL)),
            Self::ZhCn => Some(catalog(include_str!("zh-CN.txt"), &ZH)),
        }
    }

    pub fn tr(self, en: &'static str) -> &'static str {
        self.table().and_then(|t| t.get(en).copied()).unwrap_or(en)
    }

    fn plural(self, n: u64, one: &str, many: &str, pl: [&str; 3]) -> String {
        let word = match self {
            // Chinese has no plural endings. A count keeps its own measure word, e.g. "3个窗口".
            Self::ZhCn => {
                if let Some(s) = self.table().and_then(|t| t.get(many)) {
                    return format!("{n}{s}");
                }
                if n == 1 {
                    one
                } else {
                    many
                }
            }
            Self::Pl => match (n, n % 10, n % 100) {
                (1, ..) => pl[0],
                (_, 2..=4, t) if !(12..=14).contains(&t) => pl[1],
                _ => pl[2],
            },
            Self::En if n == 1 => one,
            Self::En => many,
        };
        format!("{n} {word}")
    }

    fn weekday(self, w: usize) -> &'static str {
        match self {
            Self::En => DAYS[w % 7],
            Self::Pl => DAYS_PL[w % 7],
            Self::ZhCn => DAYS_ZH[w % 7],
        }
    }

    fn weekday_short(self, w: usize) -> &'static str {
        match self {
            Self::En => &DAYS[w % 7][..3],
            Self::Pl => SHORT_PL[w % 7],
            Self::ZhCn => SHORT_ZH[w % 7],
        }
    }

    fn month(self, m: u8) -> &'static str {
        let i = (m.max(1) as usize - 1) % 12;
        match self {
            Self::En => MONTHS[i],
            Self::Pl => MONTHS_PL_NOM[i],
            Self::ZhCn => MONTHS_ZH[i],
        }
    }

    fn month_year(self, d: Date) -> String {
        let m = self.month(d.m);
        if self == Self::ZhCn {
            format!("{}年{m}", d.y)
        } else {
            format!("{m} {}", d.y)
        }
    }

    fn short_date(self, d: Date) -> String {
        let w = self.weekday_short(d.weekday());
        if self == Self::ZhCn {
            format!("{}日 {w}", d.d)
        } else {
            format!("{w} {}", d.d)
        }
    }

    fn long_date(self, d: Date) -> String {
        let w = self.weekday(d.weekday());
        match self {
            Self::En => format!("{w}, {} {}", self.month(d.m), d.d),
            Self::Pl => format!("{w}, {} {}", d.d, MONTHS_PL[(d.m.max(1) as usize - 1) % 12]),
            Self::ZhCn => format!("{}{}日 {w}", self.month(d.m), d.d),
        }
    }
}

static ACTIVE: AtomicU8 = AtomicU8::new(Locale::En as u8);

pub fn set_language(lang: Locale) {
    ACTIVE.store(lang as u8, Ordering::Relaxed);
}
pub fn language() -> Locale {
    match ACTIVE.load(Ordering::Relaxed) {
        v if v == Locale::ZhCn as u8 => Locale::ZhCn,
        v if v == Locale::Pl as u8 => Locale::Pl,
        _ => Locale::En,
    }
}
/// Compatibility helper for callers that only opt in to Polish.
pub fn set_polish(on: bool) {
    set_language(if on { Locale::Pl } else { Locale::En });
}
pub fn polish() -> bool {
    language() == Locale::Pl
}
pub fn tr(en: &'static str) -> &'static str {
    language().tr(en)
}
pub fn known(en: &str) -> bool {
    [Locale::Pl, Locale::ZhCn].iter().all(|l| l.table().is_some_and(|t| t.contains_key(en)))
}

/// `n` of something; the Polish forms differ by number, the Chinese form includes its measure word.
pub fn plural(n: u64, one: &str, many: &str, pl: [&str; 3]) -> String {
    language().plural(n, one, many, pl)
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTHS_PL: [&str; 12] = ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"];
const MONTHS_PL_NOM: [&str; 12] = ["Styczeń", "Luty", "Marzec", "Kwiecień", "Maj", "Czerwiec", "Lipiec", "Sierpień", "Wrzesień", "Październik", "Listopad", "Grudzień"];
const MONTHS_ZH: [&str; 12] = ["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const DAYS_PL: [&str; 7] = ["poniedziałek", "wtorek", "środa", "czwartek", "piątek", "sobota", "niedziela"];
const SHORT_PL: [&str; 7] = ["pon.", "wt.", "śr.", "czw.", "pt.", "sob.", "niedz."];
const DAYS_ZH: [&str; 7] = ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"];
const SHORT_ZH: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

pub fn weekday(w: usize) -> &'static str {
    language().weekday(w)
}
pub fn weekday_short(w: usize) -> &'static str {
    language().weekday_short(w)
}
pub fn month(m: u8) -> &'static str {
    language().month(m)
}
pub fn month_year(d: Date) -> String {
    language().month_year(d)
}
pub fn short_date(d: Date) -> String {
    language().short_date(d)
}
/// Polish names of days are written small, but not at the beginning of a line.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}
pub fn long_date(d: Date) -> String {
    language().long_date(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plurals_and_dates() {
        let p = ["plik", "pliki", "plików"];
        let f = |l: Locale, n| l.plural(n, "file", "files", p);
        assert_eq!([f(Locale::En, 1), f(Locale::En, 2)], ["1 file", "2 files"]);
        assert_eq!((0..7).map(|w| capital(Locale::Pl.weekday(w))).collect::<String>(), "PoniedziałekWtorekŚrodaCzwartekPiątekSobotaNiedziela");
        assert_eq!([1, 3, 5, 12, 22].map(|n| f(Locale::Pl, n)), ["1 plik", "3 pliki", "5 plików", "12 plików", "22 pliki"]);
        assert_eq!(Locale::ZhCn.plural(3, "day", "days", ["dzień", "dni", "dni"]), "3天");
        let d = Date::new(2026, 12, 24);
        assert_eq!(Locale::En.long_date(d), "Thursday, December 24");
        assert_eq!(Locale::Pl.long_date(d), "czwartek, 24 grudnia");
        assert_eq!(Locale::ZhCn.long_date(d), "12月24日 星期四");
        assert_eq!(Locale::ZhCn.month_year(d), "2026年12月");
        assert_eq!(Locale::ZhCn.short_date(d), "24日 周四");
    }

    #[test]
    fn display_language_and_script_win_over_regional_format() {
        for tag in ["zh-CN", "zh-SG", "zh-Hans", "zH-hAnS-tW", "zh_CHS"] {
            assert_eq!(Locale::system(tag, "en-US"), Locale::ZhCn, "{tag}");
        }
        for tag in ["zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-Hant-CN", "zh-CHT", "zh", "en-US", "de-DE"] {
            assert_eq!(Locale::system(tag, "zh-CN"), Locale::En, "{tag}");
        }
        assert_eq!(Locale::system("", "zh-CN"), Locale::ZhCn);
        assert_eq!(Locale::system("pl-PL", "en-US"), Locale::Pl);
        assert_eq!(Locale::system("en-US", "pl-PL"), Locale::Pl);
        assert_eq!(Locale::system("", ""), Locale::En);
    }
}
