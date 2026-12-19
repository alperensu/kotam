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
                io.run(&exe, &args, &[], Duration::from_secs(30))
            })
            .and_then(|text| parse(self.key(), &text, now));
        result.unwrap_or_else(|e| vec![unknown(self.key(), e)])
    }
}
fn parse(key: &str, text: &str, now: Time) -> Result<Vec<Pool>, Error> {
    let value: Value = serde_json::from_str(text).map_err(|_| Error::Invalid)?;
    let object = value.as_object().ok_or(Error::Invalid)?;
    let map: serde_json::Map<String, Value> = if object.contains_key("windows") {
        serde_json::Map::from_iter([(key.to_owned(), value)])
    } else {
        object
            .iter()
            .filter(|(k, v)| !k.trim().is_empty() && !k.starts_with('_') && v["windows"].is_array())
            .take(CUSTOM_LIMIT)
            .map(|(k, v)| {
                (
                    format!("ozel:{}:havuz:{}", key_component(key), key_component(k)),
                    v.clone(),
                )
            })
            .collect()
    };
    if map.is_empty() {
        return Err(Error::Invalid);
    }
    let mut pools = crate::model::parse(&Value::Object(map.clone()).to_string(), now)
        .map_err(|_| Error::Invalid)?
        .pools;
    pools.retain(|p| map.contains_key(&p.key));
    for p in &mut pools {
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
