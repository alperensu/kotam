use super::*;
pub struct Copilot {
    pub paths: Option<OsString>,
    pub user: Option<String>,
}
impl Copilot {
    fn program(&self) -> Option<PathBuf> {
        full_program("gh", self.paths.clone())
    }
    fn request(&self, io: &dyn Io) -> Result<Value, Error> {
        let exe = self.program().ok_or(Error::Process)?;
        let timeout = Duration::from_secs(20);
        let start = std::time::Instant::now();
        let mut env = vec![
            ("GH_HOST", None),
            ("GH_ENTERPRISE_TOKEN", None),
            ("GITHUB_ENTERPRISE_TOKEN", None),
            ("GITHUB_TOKEN", None),
            ("GH_TOKEN", None),
        ];
        let token = if let Some(user) = self.user.as_deref().filter(|s| !s.is_empty()) {
            let token = io.run(
                &exe,
                &["auth", "token", "-h", "github.com", "-u", user],
                &env,
                timeout,
            )?;
            if token.trim().is_empty() {
                return Err(Error::Process);
            }
            Some(token)
        } else {
            None
        };
        if let Some(token) = &token {
            env[4].1 = Some(token.trim());
        }
        let text = io.run(
            &exe,
            &["api", "copilot_internal/user", "--hostname", "github.com"],
            &env,
            timeout.saturating_sub(start.elapsed()),
        )?;
        serde_json::from_str(&text).map_err(|_| Error::Invalid)
    }
}
impl Provider for Copilot {
    fn key(&self) -> &str {
        "copilot"
    }
    fn detect(&self) -> bool {
        self.program().is_some()
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(600)
    }
    fn read(&mut self, io: &dyn Io, now: Time) -> Vec<Pool> {
        vec![match self.request(io) {
            Ok(data) => parse(&data, now),
            Err(_) => unavailable("gh request failed"),
        }]
    }
}
fn unavailable(warning: &str) -> Pool {
    let mut pool = unknown("copilot", warning);
    pool.windows
        .push(window("premium (monthly)".into(), None, None));
    pool
}
fn parse(data: &Value, now: Time) -> Pool {
    let snap = &data["quota_snapshots"]["premium_interactions"];
    let mut pool = Pool {
        key: "copilot".into(),
        plan: plan(&data["copilot_plan"]),
        age: Some(0.0),
        observed: Some(now),
        ..Default::default()
    };
    if pool.plan.is_empty() {
        pool.plan = plan(&data["plan"]);
    }
    if snap["unlimited"] == true {
        pool.windows.push(Window {
            name: "premium (monthly)".into(),
            unlimited: true,
            ..Default::default()
        });
        return pool;
    }
    let Some((ent, rem)) = snap["entitlement"]
        .as_f64()
        .filter(|v| *v > 0.0)
        .zip(snap["remaining"].as_f64().filter(|v| *v >= 0.0))
    else {
        return unavailable("Copilot premium quota fields missing/invalid");
    };
    let pct = snap["percent_remaining"]
        .as_f64()
        .unwrap_or(rem / ent * 100.0)
        .clamp(0.0, 100.0);
    let reset = iso(&data["quota_reset_date_utc"]);
    let mut w = window("premium (monthly)".into(), Some(100.0 - pct), reset);
    w.remaining = Some(rem);
    w.entitlement = Some(ent);
    w.unknown |= !data["quota_reset_date_utc"].is_null() && reset.is_none();
    pool.windows.push(w);
    pool
}
#[cfg(test)]
mod tests {
    use super::super::fixtures::{Fake, Reply, programs};
    use super::*;
    #[test]
    fn selected_account_and_bad_json() {
        let root = programs("gh", &["gh.exe"]);
        let mut p = Copilot {
            paths: Some(root.into_os_string()),
            user: Some("example-user".into()),
        };
        assert!(p.detect());
        let fake = Fake::new([
            Reply::Command {
                args: &["auth", "token", "-h", "github.com", "-u", "example-user"],
                token: None,
                result: Ok("test-token\n".into()),
            },
            Reply::Command {
                args: &["api", "copilot_internal/user", "--hostname", "github.com"],
                token: Some("test-token"),
                result: Ok(include_str!("../../tests/ornekler/copilot.json").into()),
            },
            Reply::Command {
                args: &["api", "copilot_internal/user", "--hostname", "github.com"],
                token: None,
                result: Ok("{".into()),
            },
            Reply::Command {
                args: &["api", "copilot_internal/user", "--hostname", "github.com"],
                token: None,
                result: Err(Error::Process),
            },
            Reply::Command {
                args: &["api", "copilot_internal/user", "--hostname", "github.com"],
                token: None,
                result: Ok("{}".into()),
            },
            Reply::Command {
                args: &["api", "copilot_internal/user", "--hostname", "github.com"],
                token: None,
                result: Ok(
                    r#"{"quota_snapshots":{"premium_interactions":{"unlimited":true}}}"#.into(),
                ),
            },
        ]);
        let now = chrono::Utc::now();
        assert_eq!(p.read(&fake, now)[0].windows[0].remaining, Some(60.0));
        p.user = None;
        let failed = &p.read(&fake, now)[0];
        assert!(failed.windows[0].unknown);
        assert_eq!(failed.warnings, ["gh request failed"]);
        let failed = &p.read(&fake, now)[0];
        assert!(failed.windows[0].unknown);
        assert_eq!(failed.warnings, ["gh request failed"]);
        let missing = &p.read(&fake, now)[0];
        assert!(missing.windows[0].unknown);
        assert_eq!(
            missing.warnings,
            ["Copilot premium quota fields missing/invalid"]
        );
        let unlimited = &p.read(&fake, now)[0];
        assert!(unlimited.windows[0].unlimited);
        assert!(unlimited.windows[0].known(now));
        assert_eq!(unlimited.windows[0].left(now), None);
        assert!(
            !Copilot {
                paths: None,
                user: None
            }
            .detect()
        );
    }
    #[test]
    fn parsing() {
        let now = chrono::Utc::now();
        let v = serde_json::from_str(include_str!("../../tests/ornekler/copilot.json")).unwrap();
        let p = parse(&v, now);
        assert_eq!(p.plan, "Pro");
        assert_eq!(p.windows[0].used, Some(70.0));
        let missing = parse(&Value::Null, now);
        assert!(missing.windows[0].unknown);
        assert_eq!(
            missing.warnings,
            ["Copilot premium quota fields missing/invalid"]
        );
        assert!(
            parse(
                &serde_json::json!({"quota_snapshots":{"premium_interactions":{"unlimited":true}}}),
                now
            )
            .windows[0]
                .unlimited
        );
    }
}
