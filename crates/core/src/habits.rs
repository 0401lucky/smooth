//! Local ranking of previously selected apps and system tools. Search text is never an input.
//! Callers ask for a lift only after the normal search has already matched the item.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Pick {
    times: u32,
    /// Unix seconds, for bounded eviction.
    last: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Habits {
    #[serde(deserialize_with = "bounded")]
    picks: BTreeMap<u64, Pick>,
}

const MOST: usize = 400;
const LONGEST: usize = 260;

/// Refuse over-budget external files while decoding instead of allocating every entry and trimming later.
fn bounded<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<u64, Pick>, D::Error> {
    struct Reader;
    impl<'de> serde::de::Visitor<'de> for Reader {
        type Value = BTreeMap<u64, Pick>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("at most 400 distinct app choices")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut picks = BTreeMap::new();
            while let Some(id) = map.next_key()? {
                if picks.len() == MOST || picks.contains_key(&id) {
                    return Err(serde::de::Error::custom("duplicate or too many app choices"));
                }
                let p: Pick = map.next_value()?;
                if p.times == 0 {
                    return Err(serde::de::Error::custom("empty app choice"));
                }
                picks.insert(id, p);
            }
            Ok(picks)
        }
    }
    d.deserialize_map(Reader)
}

/// A stable, non-secret identifier for a chosen catalog entry. The digest is a grouping key,
/// not encryption. Don't put the user's typed text, a visited URL, or a document path in it.
fn key(selected: &str) -> Option<u64> {
    if selected.trim().is_empty() || selected.len() > LONGEST {
        return None;
    }
    Some(selected.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3)))
}
impl Habits {
    pub fn load(path: &std::path::Path) -> Self {
        // Includes indentation and room for 400 full-width counters/identifiers.
        crate::store::load_limited(path, 128 * 1024)
    }
    pub fn learn(&mut self, selected: &str, now: i64) {
        let Some(k) = key(selected) else { return };
        let p = self.picks.entry(k).or_insert(Pick { times: 0, last: now });
        p.times = p.times.saturating_add(1);
        p.last = now;
        if self.picks.len() > MOST {
            if let Some(oldest) = self.picks.iter().min_by_key(|(id, p)| (p.last, **id)).map(|(id, _)| *id) {
                self.picks.remove(&oldest);
            }
        }
    }
    pub fn lift(&self, selected: &str) -> i32 {
        key(selected).and_then(|k| self.picks.get(&k)).map_or(0, |p| 120 + 90 * (p.times.clamp(1, 3) as i32 - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chosen_catalog_entries_get_a_lift() {
        let mut h = Habits::default();
        assert_eq!(h.lift("app:chrome"), 0);
        h.learn("app:chrome", 1);
        assert_eq!((h.lift("app:chrome"), h.lift("tool:chrome"), h.lift("app:drive")), (120, 0, 0));
        (2..6).for_each(|t| h.learn("app:chrome", t));
        assert_eq!(h.lift("app:chrome"), 300);
    }
    #[test]
    fn rankings_round_trip_without_paths_queries_or_urls() {
        let mut h = Habits::default();
        let a = r"app:C:\Synthetic Profile\Example.exe";
        h.learn(a, 1);
        h.learn("tool:widget", 3);
        let bytes = serde_json::to_string(&h).unwrap();
        for not_saved in ["typed", "Synthetic", ".exe", "widget", "https:"] {
            assert!(!bytes.contains(not_saved));
        }
        assert_eq!(serde_json::from_str::<Habits>(&bytes).unwrap().lift(a), 120);
    }
    #[test]
    fn external_rankings_are_bounded_on_load_and_an_invalid_original_is_saved() {
        let dir = std::env::temp_dir().join(format!("smooth-ranking-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app-picks-v1.json");
        let json = |n| serde_json::json!({ "picks": (0..n).map(|i| (i.to_string(), serde_json::json!({"times":1, "last":i}))).collect::<serde_json::Map<_, _>>() }).to_string();
        std::fs::write(&path, json(MOST)).unwrap();
        assert_eq!(Habits::load(&path).picks.len(), MOST);
        for text in [json(801), " ".repeat(128 * 1024 + 1)] {
            std::fs::write(&path, &text).unwrap();
            assert!(Habits::load(&path).picks.is_empty());
            assert_eq!(std::fs::read_to_string(path.with_extension("bad")).unwrap(), text);
            assert!(!path.exists());
            let mut fresh = Habits::default();
            fresh.learn("app:example", 1);
            crate::store::save(&path, &fresh).unwrap();
            assert_eq!(Habits::load(&path), fresh);
            assert_eq!(std::fs::read_to_string(path.with_extension("bad")).unwrap(), text);
            std::fs::remove_file(path.with_extension("bad")).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn it_does_not_grow_without_end() {
        let mut h = Habits::default();
        for i in 0..MOST as i64 + 50 {
            h.learn(&format!("app:{i}"), i);
        }
        assert_eq!((h.lift("app:0"), h.lift(&format!("app:{}", MOST + 49))), (0, 120));
        for name in ["", " ", &"x".repeat(LONGEST + 1)] {
            h.learn(name, 999);
        }
        assert_eq!(h.picks.len(), MOST);
        assert!(h.picks.values().all(|p| p.last < 999));
    }
}
