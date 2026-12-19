use super::*;
use crate::storage::CustomConfig;
pub struct Custom {
    pub config: CustomConfig,
    pub paths: Option<OsString>,
}
impl Custom {
    fn program(&self) -> Option<PathBuf> {
        full_program(self.config.komut.first()?, self.paths.clone())
    }
}
impl Provider for Custom {
    fn key(&self) -> &str {
        &self.config.ad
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
    let mut map = value.as_object().ok_or(Error::Invalid)?.clone();
    if map.contains_key("windows") {
        map = serde_json::Map::from_iter([(key.to_owned(), value)]);
    }
    map.retain(|k, v| {
        k != "kotam" && !k.starts_with('_') && v.is_object() && v["windows"].is_array()
    });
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
