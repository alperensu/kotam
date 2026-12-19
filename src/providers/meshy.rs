use super::*;
pub struct Meshy {
    pub cache: PathBuf,
    pub monthly: Option<f64>,
}
impl Meshy {
    fn token(&self) -> Option<String> {
        std::env::var("MESHY_API_KEY")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| self.cached_token())
    }
    fn cached_token(&self) -> Option<String> {
        #[derive(serde::Deserialize)]
        struct Config {
            #[serde(rename = "mcpServers")]
            servers: Servers,
        }
        #[derive(serde::Deserialize)]
        struct Servers {
            meshy: Server,
        }
        #[derive(serde::Deserialize)]
        struct Server {
            env: Env,
        }
        #[derive(serde::Deserialize)]
        struct Env {
            #[serde(rename = "MESHY_API_KEY")]
            key: String,
        }
        let config: Config = read_json(&self.cache).ok()?;
        let key = config.servers.meshy.env.key;
        (!key.is_empty()).then_some(key)
    }
    fn read_with_token(&self, io: &dyn Io, now: Time, token: Option<String>) -> Vec<Pool> {
        let result = token.ok_or(Error::Read).and_then(|token| {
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
        self.read_with_token(io, now, self.token())
    }
}
fn parse(data: &Value, allowance: Option<f64>, now: Time) -> Pool {
    let Some(balance) = data["balance"].as_f64().filter(|n| *n >= 0.0) else {
        return unknown("meshy", Error::Invalid);
    };
    let allowance = allowance
        .or_else(|| data["monthly_credits"].as_f64())
        .filter(|v| *v > 0.0 && v.is_finite());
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
            cache: "tests/ornekler/meshy-config.json".into(),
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
        assert_eq!(
            p.read_with_token(&fake, now, p.cached_token())[0].windows[0].remaining,
            Some(60.0)
        );
        assert!(
            !p.read_with_token(&fake, now, p.cached_token())[0].warnings[0].contains("test-token")
        );
        p.cache = "tests/ornekler/absent.json".into();
        assert!(p.cached_token().is_none());
    }
    #[test]
    fn balance_and_detection() {
        let now = chrono::Utc::now();
        let v = serde_json::from_str(include_str!("../../tests/ornekler/meshy.json")).unwrap();
        assert_eq!(parse(&v, None, now).windows[0].remaining, Some(60.0));
        assert_eq!(parse(&v, None, now).windows[0].used, Some(70.0));
        assert_eq!(
            parse(&serde_json::json!({"balance":60}), None, now).windows[0].used,
            None
        );
        assert!(parse(&v, None, now).windows[0].known(now));
        assert_eq!(parse(&v, Some(200.0), now).windows[0].used, Some(70.0));
        assert!(parse(&Value::Null, None, now).windows.is_empty());
        let source = Meshy {
            cache: "tests/ornekler/meshy-config.json".into(),
            monthly: None,
        };
        assert!(source.cached_token().is_some());
        assert_eq!(source.cached_token().as_deref(), Some("test-token"));
    }
}
