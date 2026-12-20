use super::*;
use crate::storage::CustomConfig;
pub struct Custom {
    pub config: CustomConfig,
    pub key: String,
    pub paths: Option<OsString>,
}
impl Custom {
    fn program(&self) -> Option<PathBuf> {
        full_program(self.config.komut.first()?, self.paths.clone())
    }
}
impl Provider for Custom {
    fn key(&self) -> &str {
        &self.key
    }
    fn detect(&self) -> bool {
        self.program().is_some()
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(u64::from(self.config.aralik_dk.max(1)) * 60)
    }
    fn read(&mut self, io: &dyn Io, now: Time) -> Vec<Pool> {
        let result = self
            .program()
            .ok_or(Error::Process)
            .and_then(|exe| {
                let args: Vec<_> = self.config.komut[1..].iter().map(String::as_str).collect();
                let names = secret_env_names();
                let env: Vec<_> = names.iter().map(|n| (n.as_os_str(), None)).collect();
                io.run(&exe, &args, &env, Duration::from_secs(30))
            })
            .and_then(|text| parse(self.key(), &text, now));
        result.unwrap_or_else(|e| vec![unknown(self.key(), e)])
    }
}
const WINDOW_LIMIT: usize = 10;
const WARNING_LIMIT: usize = 10;
const TEXT_LIMIT: usize = 200;
/// Most characters of a pool key a custom command may name.
const KEY_LIMIT: usize = 80;
fn clip(text: &mut String) {
    if let Some((end, _)) = text.char_indices().nth(TEXT_LIMIT) {
        text.truncate(end);
    }
}
/// Cleans the text a custom command supplies for display: the plan and each
/// window name go through the shared filter. A window whose name is empty
/// afterwards is dropped, like one without a name.
fn limit_windows(value: &mut Value) {
    if let Some(plan) = value["plan"].as_str() {
        value["plan"] = Value::String(crate::i18n::display_safe(plan, TEXT_LIMIT));
    }
    if let Some(windows) = value["windows"].as_array_mut() {
        windows.truncate(WINDOW_LIMIT);
        windows.retain_mut(|w| {
            let Some(name) = w["name"].as_str() else {
                return true;
            };
            let clean = crate::i18n::display_safe(name, TEXT_LIMIT);
            let keep = !clean.is_empty();
            w["name"] = Value::String(clean);
            keep
        });
    }
}
fn parse(key: &str, text: &str, now: Time) -> Result<Vec<Pool>, Error> {
    let value: Value = serde_json::from_str(text).map_err(|_| Error::Invalid)?;
    let object = value.as_object().ok_or(Error::Invalid)?;
    let mut map: serde_json::Map<String, Value> = if object.contains_key("windows") {
        serde_json::Map::from_iter([(key.to_owned(), value)])
    } else {
        let mut map = serde_json::Map::new();
        for (k, v) in object
            .iter()
            .filter(|(_, v)| v["windows"].is_array())
            .filter_map(|(k, v)| {
                let k = crate::i18n::display_safe(k, KEY_LIMIT);
                (!k.is_empty() && !k.starts_with('_')).then_some((k, v))
            })
            .take(CUSTOM_LIMIT)
        {
            let base = format!(
                "ozel:{}:havuz:{}",
                key_component(key),
                key_component(&bounded_name(&k))
            );
            let mut key = base.clone();
            let mut count = 2;
            while map.contains_key(&key) {
                key = format!("{base}:{count}");
                count += 1;
            }
            map.insert(key, v.clone());
        }
        map
    };
    if map.is_empty() {
        return Err(Error::Invalid);
    }
    map.values_mut().for_each(limit_windows);
    let mut pools = crate::model::parse(&Value::Object(map.clone()).to_string(), now)
        .map_err(|_| Error::Invalid)?
        .pools;
    pools.retain(|p| map.contains_key(&p.key));
    for p in &mut pools {
        clip(&mut p.plan);
        p.warnings.truncate(WARNING_LIMIT);
        p.warnings.iter_mut().for_each(clip);
        p.windows.iter_mut().for_each(|w| clip(&mut w.name));
        p.observed = Some(
            now - chrono::Duration::seconds(
                (p.age.unwrap_or(0.0) * 60.0).min(1_000_000_000.0) as i64
            ),
        );
    }
    Ok(pools)
}
#[cfg(test)]
mod tests {
    use super::super::fixtures::{Fake, Reply, programs};
    use super::*;
    #[test]
    fn only_explicit_configured_program() {
        let root = programs("custom", &["example.exe"]);
        let mut p = Custom {
            key: "ozel:Example".into(),
            config: CustomConfig {
                ad: "Example".into(),
                komut: vec!["example.exe".into(), "--json".into()],
                aralik_dk: 3,
            },
            paths: Some(root.into_os_string()),
        };
        assert!(p.detect());
        let fake = Fake::new([Reply::Command {
            args: &["--json"],
            token: None,
            result: Ok(r#"{"windows":[{"name":"test","used_percent":25}]}"#.into()),
        }]);
        assert_eq!(
            p.read(&fake, chrono::Utc::now())[0].windows[0].used,
            Some(25.0)
        );
        p.config.komut.clear();
        assert!(!p.detect());
    }
    #[test]
    fn custom_keys_and_pool_limits() {
        let c = Config {
            ozel: ["claude", "Demo", "Demo", "", "ozel:Demo"]
                .iter()
                .map(|name| CustomConfig {
                    ad: (*name).into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let keys: Vec<_> = custom_keys(&c).into_iter().map(|(_, key)| key).collect();
        assert_eq!(
            keys,
            ["ozel:claude", "Demo", "ozel:Demo", "ozel:ozel%3ADemo"]
        );
        let map: serde_json::Map<String, Value> = (0..21)
            .map(|n| (format!("pool-{n}"), serde_json::json!({"windows":[]})))
            .collect();
        let pools = parse("Demo", &Value::Object(map).to_string(), chrono::Utc::now()).unwrap();
        assert_eq!(pools.len(), CUSTOM_LIMIT);
        assert!(pools.iter().all(|p| p.key.starts_with("ozel:Demo:havuz:")));
        let pools = parse("Demo", r#"{"claude":{"windows":[]}}"#, chrono::Utc::now()).unwrap();
        assert_eq!(pools[0].key, "ozel:Demo:havuz:claude");
    }
    #[test]
    fn window_warning_and_text_limits() {
        let long = "ü".repeat(300);
        let windows: Vec<_> = (0..15)
            .map(|n| serde_json::json!({"name": format!("{long}{n}"), "used_percent": 10}))
            .collect();
        let warnings = vec![long.clone(); 15];
        let json = serde_json::json!({"plan": long, "warnings": warnings, "windows": windows});
        let now = chrono::Utc::now();
        let pools = parse("example", &json.to_string(), now).unwrap();
        assert_eq!(pools[0].windows.len(), 10);
        assert_eq!(pools[0].warnings.len(), 10);
        assert_eq!(pools[0].plan.chars().count(), 200);
        assert!(
            pools[0]
                .windows
                .iter()
                .all(|w| w.name.chars().count() == 200)
        );
        assert!(pools[0].warnings.iter().all(|w| w.chars().count() == 200));
        let nested = serde_json::json!({"a": json}).to_string();
        let pools = parse("example", &nested, now).unwrap();
        assert_eq!(pools[0].windows.len(), 10);
    }
    #[test]
    fn custom_names_are_bounded_and_collisions_preserved() {
        let long = "ü".repeat(100);
        let c = Config {
            ozel: vec![CustomConfig {
                ad: long.clone(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let keys = custom_keys(&c);
        assert_eq!(keys[0].1.chars().count(), 80);
        let map = serde_json::json!({format!("{long}a"): {"windows":[]}, format!("{long}b"): {"windows":[]}});
        let pools = parse("Demo", &map.to_string(), chrono::Utc::now()).unwrap();
        assert_eq!(pools.len(), 2);
        assert_eq!(pools[0].key, format!("ozel:Demo:havuz:{}", "ü".repeat(80)));
        assert_eq!(pools[1].key, format!("{}:2", pools[0].key));
    }
    #[test]
    fn custom_fields_are_display_safe() {
        let now = chrono::Utc::now();
        let json = serde_json::json!({
            "plan": "\u{202E}Pro\u{200B}\n  Plus\u{2028}",
            "windows": [
                {"name": "\u{202E}  Haf\u{200B}ta\u{FE0F}\tlık\n", "used_percent": 5},
                {"name": "\u{200B}\u{3164} \t", "used_percent": 6},
                {"name": "ok", "used_percent": 7}
            ]
        });
        let pools = parse("example", &json.to_string(), now).unwrap();
        assert_eq!(pools[0].plan, "Pro Plus");
        let names: Vec<_> = pools[0].windows.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Hafta lık", "ok"]);
        let keyed = serde_json::json!({
            "\u{202E}a\u{200B}b\nc": {"windows": []},
            "\u{200B}\u{3164}": {"windows": []},
            "  ": {"windows": []},
        });
        let pools = parse("Demo", &keyed.to_string(), now).unwrap();
        assert_eq!(pools.len(), 1);
        assert_eq!(pools[0].key, "ozel:Demo:havuz:ab c");
    }
    #[test]
    fn underscore_prefix_is_checked_after_the_filter() {
        let now = chrono::Utc::now();
        let keyed = serde_json::json!({
            "\u{200B}_meta": {"windows": []},
            " _x": {"windows": []},
            "\u{034F}\u{180B}_y": {"windows": []},
            "_plain": {"windows": []},
            "ok": {"windows": []},
        });
        let pools = parse("Demo", &keyed.to_string(), now).unwrap();
        assert_eq!(pools.len(), 1);
        assert_eq!(pools[0].key, "ozel:Demo:havuz:ok");
    }
    #[test]
    fn names_that_collapse_to_one_get_distinct_pool_keys() {
        let now = chrono::Utc::now();
        let keyed = serde_json::json!({
            "a": {"windows": []},
            "a\u{200B}": {"windows": []},
            "\u{034F}a": {"windows": []},
        });
        let pools = parse("Demo", &keyed.to_string(), now).unwrap();
        let mut keys: Vec<_> = pools.iter().map(|p| p.key.clone()).collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "ozel:Demo:havuz:a",
                "ozel:Demo:havuz:a:2",
                "ozel:Demo:havuz:a:3"
            ]
        );
    }
    #[test]
    fn config_names_are_filtered_before_reserved_and_duplicate_checks() {
        let c = Config {
            ozel: [
                "\u{200B}claude",
                "\u{200B}kotam",
                "\u{200B}ozel:x",
                "\u{200B}_x",
                "\u{200B}\u{3164}",
                "Demo\u{202E}",
                "\u{200B}Demo",
                "a\tb",
            ]
            .iter()
            .map(|name| CustomConfig {
                ad: (*name).into(),
                ..Default::default()
            })
            .collect(),
            ..Default::default()
        };
        let keys: Vec<_> = custom_keys(&c).into_iter().map(|(_, key)| key).collect();
        assert_eq!(
            keys,
            [
                "ozel:claude",
                "ozel:kotam",
                "ozel:ozel%3Ax",
                "ozel:_x",
                "Demo",
                "ozel:Demo",
                "a b"
            ]
        );
    }
    #[test]
    fn both_schemas_and_invalid() {
        let now = chrono::Utc::now();
        let p = parse("example", r#"{"plan":"Demo","windows":[{"name":"custom","used_percent":0,"length_minutes":300}]}"#, now).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].windows[0].length(), Some(18000.0));
        assert_eq!(p[0].windows[0].left(now), Some(100.0));
        let p = parse(
            "example",
            r#"{"claude":{"windows":[]},"codex":{"windows":[]}}"#,
            now,
        )
        .unwrap();
        assert_eq!(p.len(), 2);
        assert!(parse("example", "{", now).is_err());
        assert!(parse("example", "{}", now).is_err());
    }
}
