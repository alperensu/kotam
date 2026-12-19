use super::*;

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Credentials {
    claude_ai_oauth: Oauth,
}
#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Oauth {
    access_token: String,
    expires_at: Option<f64>,
    subscription_type: Value,
}
pub struct Claude {
    pub credentials: PathBuf,
    pub cache: PathBuf,
    pub retry_at: Option<Time>,
    pub last: Option<Pool>,
}
impl Claude {
    pub fn new(home: &Path) -> Self {
        Self {
            credentials: home.join(".claude/.credentials.json"),
            cache: home.join(".claude.json"),
            retry_at: None,
            last: None,
        }
    }
    fn live(&self, io: &dyn Io, now: Time, oauth: &Oauth) -> Result<Pool, Error> {
        if oauth
            .expires_at
            .is_some_and(|ms| ms <= now.timestamp_millis() as f64)
        {
            return Err(Error::Login);
        }
        let token = &oauth.access_token;
        if token.is_empty() {
            return Err(Error::Login);
        }
        let auth = format!("Bearer {token}");
        let data = io.get(
            "https://api.anthropic.com/api/oauth/usage",
            &[
                ("Authorization", &auth),
                ("anthropic-beta", "oauth-2025-04-20"),
                ("User-Agent", concat!("Kotam/", env!("CARGO_PKG_VERSION"))),
            ],
            Duration::from_secs(15),
        )?;
        let mut pool = parse_usage(&data);
        if pool.windows.is_empty() {
            return Err(Error::Invalid);
        }
        pool.plan = plan(&oauth.subscription_type);
        measured_age(&mut pool, Some(now), now);
        Ok(pool)
    }
    fn read_one(&mut self, io: &dyn Io, now: Time) -> Pool {
        if self.retry_at.is_some_and(|t| t > now) {
            self.adopt_fresh_cache(now, &Oauth::default());
            return self.rate_limited(now);
        }
        let creds: Credentials = read_json(&self.credentials).unwrap_or_default();
        let oauth = &creds.claude_ai_oauth;
        match self.live(io, now, oauth) {
            Ok(pool) => {
                if pool.narrowest(now).is_some() {
                    self.last = Some(pool.clone());
                }
                pool
            }
            Err(error @ (Error::Http(429) | Error::RateLimited(_))) => {
                let seconds = match error {
                    Error::RateLimited(Some(s)) => s.clamp(900, 7200),
                    _ => 900,
                };
                self.retry_at = Some(now + chrono::Duration::seconds(seconds as i64));
                self.adopt_fresh_cache(now, oauth);
                self.rate_limited(now)
            }
            Err(error) => {
                let mut pool = self.cached(now, oauth);
                pool.warnings.push(match error {
                    Error::Http(401 | 403) | Error::Login => Error::Login.to_string(),
                    other => other.to_string(),
                });
                pool
            }
        }
    }
    // While rate limited, a fresh `~/.claude.json` cache (written by a running Claude
    // Code) is preferred over a bounded (45 min) older live reading: the newer
    // measurement wins, a stale reading never does.
    fn adopt_fresh_cache(&mut self, now: Time, oauth: &Oauth) {
        let mut cached = self.cached(now, oauth);
        if cached.narrowest(now).is_none() {
            return;
        }
        if cached.plan.is_empty()
            && let Some(last) = &self.last
        {
            cached.plan.clone_from(&last.plan);
        }
        let newer = self
            .last
            .as_ref()
            .is_none_or(|last| last.observed.is_none_or(|t| cached.observed > Some(t)));
        if newer {
            self.last = Some(cached);
        }
    }
    fn cached(&self, now: Time, oauth: &Oauth) -> Pool {
        #[derive(serde::Deserialize, Default)]
        #[serde(default)]
        struct Cache {
            #[serde(rename = "cachedUsageUtilization")]
            usage: Value,
        }
        let data: Cache = read_json(&self.cache).unwrap_or_default();
        let cache = &data.usage;
        let mut pool = parse_usage(&cache["utilization"]);
        reject_all_zero(&mut pool);
        pool.plan = plan(&oauth.subscription_type);
        let stamp = cache["fetchedAtMs"]
            .as_f64()
            .and_then(|ms| epoch(ms / 1000.0));
        measured_age(&mut pool, stamp, now);
        if pool.windows.is_empty() {
            pool.warnings.push("no cachedUsageUtilization".into());
        }
        pool
    }
    fn rate_limited(&self, now: Time) -> Pool {
        let mut pool = self.last.clone().unwrap_or_else(|| Pool {
            key: "claude".into(),
            ..Default::default()
        });
        if pool.observed.is_some() {
            let stamp = pool.observed;
            measured_age(&mut pool, stamp, now);
        }
        let minutes = self
            .retry_at
            .map_or(15, |t| ((t - now).num_seconds().max(0) + 59) / 60);
        pool.warnings
            .push(format!("Claude rate limited; retry in {minutes} min"));
        pool
    }
}
impl Provider for Claude {
    fn key(&self) -> &str {
        "claude"
    }
    fn detect(&self) -> bool {
        self.credentials.is_file()
            || self.cache.is_file()
            || self.credentials.parent().is_some_and(Path::is_dir)
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(180)
    }
    fn read(&mut self, io: &dyn Io, now: Time) -> Vec<Pool> {
        vec![self.read_one(io, now)]
    }
}
fn parse_usage(value: &Value) -> Pool {
    let mut pool = Pool {
        key: "claude".into(),
        ..Default::default()
    };
    if let Some(map) = value.as_object() {
        let mut keys = vec!["five_hour", "seven_day"];
        keys.extend(
            map.keys()
                .map(String::as_str)
                .filter(|k| !["five_hour", "seven_day"].contains(k)),
        );
        for key in keys {
            let source = &value[key];
            if source["utilization"].is_null() {
                continue;
            }
            let name = match key {
                "five_hour" => "5-hour".into(),
                "seven_day" => "7-day".into(),
                _ => key
                    .replace("seven_day", "7-day")
                    .replace("five_hour", "5-hour")
                    .replace('_', " "),
            };
            let reset = iso(&source["resets_at"]);
            let mut w = window(name, percent(&source["utilization"]), reset);
            w.unknown |= !source["resets_at"].is_null() && reset.is_none();
            pool.windows.push(w);
        }
    }
    pool
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Fake {
        calls: AtomicUsize,
        fail: bool,
    }
    impl Io for Fake {
        fn get(&self, url: &str, headers: &[(&str, &str)], _: Duration) -> Result<Value, Error> {
            assert_eq!(url, "https://api.anthropic.com/api/oauth/usage");
            assert!(headers.contains(&("Authorization", "Bearer test-token")));
            self.calls.fetch_add(1, Ordering::Relaxed);
            if self.fail {
                Err(Error::Http(429))
            } else {
                Ok(
                    serde_json::from_str(include_str!("../../tests/ornekler/claude-usage.json"))
                        .unwrap(),
                )
            }
        }
        fn run(
            &self,
            _: &Path,
            _: &[&str],
            _: &[(&std::ffi::OsStr, Option<&str>)],
            _: Duration,
        ) -> Result<String, Error> {
            panic!("unexpected command")
        }
    }
    fn fixture() -> Claude {
        Claude {
            credentials: "tests/ornekler/claude-credentials.json".into(),
            cache: "tests/ornekler/nonexistent.json".into(),
            retry_at: None,
            last: None,
        }
    }
    fn now() -> Time {
        "2026-12-19T20:00:00Z".parse().unwrap()
    }
    #[test]
    fn live_zero_and_stale_rate_limited_measurement() {
        use super::super::fixtures::{Fake as ReplyIo, Reply};
        let url = "https://api.anthropic.com/api/oauth/usage";
        let fake = ReplyIo::new([
            Reply::Http {
                url,
                result: Ok(
                    serde_json::json!({"five_hour":{"utilization":0},"seven_day":{"utilization":0}}),
                ),
            },
            Reply::Http {
                url,
                result: Err(Error::RateLimited(Some(10000))),
            },
        ]);
        let mut source = fixture();
        let live = source.read_one(&fake, now());
        assert_eq!(live.windows[0].left(now()), Some(100.0));
        let later = now() + chrono::Duration::minutes(3);
        source.read_one(&fake, later);
        assert_eq!(source.retry_at, Some(later + chrono::Duration::hours(2)));
        let stale = source.read_one(&fake, later + chrono::Duration::minutes(46));
        assert!(stale.windows.iter().all(|w| w.unknown));
    }
    #[test]
    fn rate_limited_prefers_fresh_cache_over_stale_last() {
        use super::super::fixtures::{Fake as ReplyIo, Reply};
        let mut source = fixture();
        source.cache = "tests/ornekler/claude-cache.json".into();
        let cache: Value = read_json(&source.cache).unwrap();
        let stamp = epoch(
            cache["cachedUsageUtilization"]["fetchedAtMs"]
                .as_f64()
                .unwrap()
                / 1000.0,
        )
        .unwrap();
        let at = stamp + chrono::Duration::minutes(2);
        let mut old = parse_usage(&serde_json::json!({"five_hour":{"utilization":90}}));
        old.observed = Some(at - chrono::Duration::minutes(50));
        old.plan = "Max".into();
        source.last = Some(old);
        let fake = ReplyIo::new([Reply::Http {
            url: "https://api.anthropic.com/api/oauth/usage",
            result: Err(Error::RateLimited(Some(30))),
        }]);
        let pool = source.read_one(&fake, at);
        assert_eq!(pool.windows[0].left(at), Some(78.0));
        assert_eq!(pool.plan, "Max");
        // A stale cache must not replace a fresh live reading.
        let later = at + chrono::Duration::minutes(50);
        let mut fresh = parse_usage(&serde_json::json!({"five_hour":{"utilization":10}}));
        fresh.observed = Some(later - chrono::Duration::minutes(1));
        source.last = Some(fresh);
        source.retry_at = None;
        let fake = ReplyIo::new([Reply::Http {
            url: "https://api.anthropic.com/api/oauth/usage",
            result: Err(Error::RateLimited(Some(30))),
        }]);
        let pool = source.read_one(&fake, later);
        assert_eq!(pool.windows[0].left(later), Some(90.0));
    }
    #[test]
    fn backoff_without_cache() {
        use super::super::fixtures::{Fake as ReplyIo, Reply};
        let fake = ReplyIo::new([Reply::Http {
            url: "https://api.anthropic.com/api/oauth/usage",
            result: Err(Error::RateLimited(Some(30))),
        }]);
        let mut source = fixture();
        let pool = source.read_one(&fake, now());
        assert!(pool.windows.is_empty());
        assert_eq!(pool.warnings, ["Claude rate limited; retry in 15 min"]);
        assert_eq!(source.retry_at, Some(now() + chrono::Duration::minutes(15)));
    }
    #[test]
    fn live_and_backoff() {
        let mut source = fixture();
        assert!(source.detect());
        let mut fake = Fake {
            calls: AtomicUsize::new(0),
            fail: false,
        };
        let pool = source.read_one(&fake, now());
        assert_eq!(pool.plan, "Max");
        assert_eq!(pool.windows[0].left(now()), Some(78.0));
        fake.fail = true;
        let later = now() + chrono::Duration::minutes(3);
        assert_eq!(
            source.read_one(&fake, later).windows[0].left(later),
            Some(78.0)
        );
        let later = later + chrono::Duration::minutes(14);
        assert_eq!(source.read_one(&fake, later).age, Some(17.0));
        assert_eq!(fake.calls.load(Ordering::Relaxed), 2);
        source.read_one(&fake, later + chrono::Duration::minutes(1));
        assert_eq!(fake.calls.load(Ordering::Relaxed), 3);
    }
    #[test]
    fn expired_token_and_missing_fields() {
        let source = fixture();
        let fake = Fake {
            calls: AtomicUsize::new(0),
            fail: false,
        };
        let oauth = Oauth {
            access_token: "test-token".into(),
            expires_at: Some(1.0),
            ..Default::default()
        };
        assert_eq!(source.live(&fake, now(), &oauth).unwrap_err(), Error::Login);
        assert_eq!(fake.calls.load(Ordering::Relaxed), 0);
        assert!(parse_usage(&Value::Null).windows.is_empty());
        assert!(
            parse_usage(&serde_json::json!({"five_hour":{"utilization":"bad"}})).windows[0].unknown
        );
        assert!(!Error::Login.to_string().contains("test-token"));
    }
    #[test]
    fn cache_staleness_and_invalid_file() {
        let mut source = fixture();
        source.cache = "tests/ornekler/claude-cache.json".into();
        let cache: Value = read_json(&source.cache).unwrap();
        let stamp = epoch(
            cache["cachedUsageUtilization"]["fetchedAtMs"]
                .as_f64()
                .unwrap()
                / 1000.0,
        )
        .unwrap();
        assert!(
            source
                .cached(stamp + chrono::Duration::minutes(1), &Oauth::default())
                .narrowest(stamp)
                .is_some()
        );
        let stale = source.cached(stamp + chrono::Duration::minutes(46), &Oauth::default());
        assert!(stale.windows.iter().all(|w| w.unknown));
        source.cache = "tests/ornekler/malformed.json".into();
        assert!(source.cached(now(), &Oauth::default()).windows.is_empty());
        assert!(!Claude::new(Path::new("tests/ornekler/absent")).detect());
    }
}
