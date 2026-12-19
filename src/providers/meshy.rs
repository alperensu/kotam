use super::*;
pub struct Meshy {
    pub cache: PathBuf,
    pub key: Option<String>,
    pub monthly: Option<f64>,
}
impl Meshy {
    fn token(&self) -> Option<String> {
        self.key.clone().filter(|s| !s.is_empty()).or_else(|| {
            let config = read_json(&self.cache).ok()?;
            config["mcpServers"]["meshy"]["env"]["MESHY_API_KEY"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
    }
}
impl Provider for Meshy {
    fn key(&self) -> &str {
        "meshy"
    }
    fn detect(&self) -> bool {
        self.token().is_some()
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(600)
    }
    fn read(&mut self, io: &dyn Io, now: Time) -> Vec<Pool> {
        let result = self.token().ok_or(Error::Read).and_then(|token| {
            io.get(
                "https://api.meshy.ai/openapi/v1/balance",
                &[("Authorization", &format!("Bearer {token}"))],
                Duration::from_secs(8),
            )
        });
        vec![match result {
            Ok(data) => parse(&data, self.monthly, now),
            Err(e) => unknown(self.key(), e),
        }]
    }
}
fn parse(data: &Value, allowance: Option<f64>, now: Time) -> Pool {
    let Some(balance) = data["balance"].as_f64().filter(|n| *n >= 0.0) else {
        return unknown("meshy", Error::Invalid);
    };
    let allowance = allowance.filter(|v| *v > 0.0 && v.is_finite());
    let mut w = window(
        "credits used".into(),
        allowance.map(|n| (100.0 * (1.0 - balance / n)).clamp(0.0, 100.0)),
        data["monthly_resets_at"]
            .as_f64()
            .and_then(|ms| epoch(ms / 1000.0)),
    );
    w.remaining = Some(balance);
    w.entitlement = allowance;
    w.unknown = false;
    Pool {
        key: "meshy".into(),
        age: Some(0.0),
        observed: Some(now),
        windows: vec![w],
        ..Default::default()
    }
}
#[cfg(test)]
mod tests {
    use super::super::fixtures::{Fake, Reply};
    use super::*;
    #[test]
    fn endpoint_and_invalid_response() {
        let mut p = Meshy {
            key: Some("test-token".into()),
            cache: "tests/ornekler/absent.json".into(),
            monthly: None,
        };
        let url = "https://api.meshy.ai/openapi/v1/balance";
        let fake = Fake::new([
            Reply::Http {
                url,
                result: Ok(
                    serde_json::from_str(include_str!("../../tests/ornekler/meshy.json")).unwrap(),
                ),
            },
            Reply::Http {
                url,
                result: Err(Error::Invalid),
            },
        ]);
        let now = chrono::Utc::now();
        assert_eq!(p.read(&fake, now)[0].windows[0].remaining, Some(60.0));
        assert!(!p.read(&fake, now)[0].warnings[0].contains("test-token"));
        p.key = None;
        assert!(!p.detect());
    }
    #[test]
    fn balance_and_detection() {
        let now = chrono::Utc::now();
        let v = serde_json::from_str(include_str!("../../tests/ornekler/meshy.json")).unwrap();
        assert_eq!(parse(&v, None, now).windows[0].remaining, Some(60.0));
        assert_eq!(parse(&v, None, now).windows[0].used, None);
        assert!(parse(&v, None, now).windows[0].known(now));
        assert_eq!(parse(&v, Some(200.0), now).windows[0].used, Some(70.0));
        assert!(parse(&Value::Null, None, now).windows.is_empty());
        let source = Meshy {
            cache: "tests/ornekler/meshy-config.json".into(),
            key: None,
            monthly: None,
        };
        assert!(source.detect());
        assert_eq!(source.token().as_deref(), Some("test-token"));
    }
}
