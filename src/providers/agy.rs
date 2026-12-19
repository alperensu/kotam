use super::*;

pub struct Agy {
    pub local: Option<PathBuf>,
    pub paths: Option<OsString>,
    pub disabled: bool,
}
impl Agy {
    fn program(&self) -> Option<PathBuf> {
        self.local
            .as_ref()
            .map(|p| p.join("agy/bin/agy.exe"))
            .filter(|p| p.is_absolute() && p.is_file())
            .or_else(|| full_program("agy", self.paths.clone()))
    }
}
impl Provider for Agy {
    fn key(&self) -> &str {
        "antigravity"
    }
    fn detect(&self) -> bool {
        self.disabled || self.program().is_some()
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(300)
    }
    fn read(&mut self, io: &dyn Io, now: Time) -> Vec<Pool> {
        const WARNING: &str = "agy /usage was not handled as a command";
        if self.disabled {
            return vec![unknown(self.key(), WARNING)];
        }
        let result = self
            .program()
            .ok_or(Error::Process)
            .and_then(|exe| {
                io.run_agy(
                    &exe,
                    &["-p", "/usage", "--output-format", "json"],
                    Duration::from_secs(30),
                )
            })
            .and_then(|text| serde_json::from_str(&text).map_err(|_| Error::Invalid));
        let pool = match result {
            Ok(data) => parse(&data, now),
            Err(e) => unknown(self.key(), e),
        };
        self.disabled = pool.warnings.iter().any(|w| w == WARNING);
        vec![pool]
    }
}
fn parse(data: &Value, now: Time) -> Pool {
    if (data["status"] == "SUCCESS" && data["command"]["name"] != "usage")
        || data["num_turns"].as_f64().unwrap_or_default() > 0.0
        || data["usage"]["total_tokens"].as_f64().unwrap_or_default() > 0.0
    {
        return unknown("antigravity", "agy /usage was not handled as a command");
    }
    if data["status"] != "SUCCESS" {
        return unknown("antigravity", "agy /usage did not return SUCCESS");
    }
    let mut pool = Pool {
        key: "antigravity".into(),
        plan: plan(&data["command"]["data"]["plan"]),
        observed: Some(now),
        age: Some(0.0),
        ..Default::default()
    };
    let wanted = [
        ("Gemini Models", "gemini-5h", "Gemini 5-hour"),
        ("Gemini Models", "gemini-weekly", "Gemini 7-day"),
        ("Gemini 4 Argon", "gemini-argon-wtu-weekly", "Argon 7-day"),
    ];
    for (group_name, id, name) in wanted {
        for group in data["command"]["data"]["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|g| g["name"] == group_name)
            .rev()
        {
            if let Some(b) = group["buckets"]
                .as_array()
                .into_iter()
                .flatten()
                .rfind(|b| b["id"] == id)
                && let Some(rem) = b["remaining_fraction"]
                    .as_f64()
                    .filter(|n| (0.0..=1.0).contains(n))
            {
                let reset = iso(&b["reset_time"]);
                let mut w = window(
                    name.into(),
                    Some((1000.0 * (1.0 - rem)).round() / 10.0),
                    reset,
                );
                w.unknown |= !b["reset_time"].is_null() && reset.is_none();
                pool.windows.push(w);
                break;
            }
        }
    }
    if pool.windows.is_empty() {
        pool.warnings
            .push("agy /usage returned no known Gemini buckets".into());
    }
    pool
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{Fake, Reply, programs};
    use super::*;
    #[test]
    fn detection_and_fake_process() {
        let root = programs("agy", &["agy.exe"]);
        let mut p = Agy {
            local: None,
            disabled: false,
            paths: Some(root.into_os_string()),
        };
        assert!(p.detect());
        let args = &["-p", "/usage", "--output-format", "json"];
        let fake = Fake::new([
            Reply::Command {
                args,
                token: None,
                result: Ok(include_str!("../../tests/ornekler/agy.json").into()),
            },
            Reply::Command {
                args,
                token: None,
                result: Ok("{".into()),
            },
        ]);
        let now = chrono::Utc::now();
        assert_eq!(p.read(&fake, now)[0].windows[0].used, Some(25.0));
        assert!(p.read(&fake, now)[0].windows.is_empty());
        assert!(
            !Agy {
                local: None,
                disabled: false,
                paths: None
            }
            .detect()
        );
    }
    #[test]
    fn model_response_stops_session_calls() {
        let root = programs("agy-disabled", &["agy.exe"]);
        let mut p = Agy {
            local: None,
            paths: Some(root.into_os_string()),
            disabled: false,
        };
        let fake = Fake::new([Reply::Command {
            args: &["-p", "/usage", "--output-format", "json"],
            token: None,
            result: Ok(r#"{"status":"SUCCESS","command":{"name":"usage"},"num_turns":1}"#.into()),
        }]);
        let now = chrono::Utc::now();
        let first = p.read(&fake, now);
        assert!(p.disabled);
        assert_eq!(p.read(&fake, now)[0].warnings, first[0].warnings);
    }
    #[test]
    fn parse_and_reject_model_response() {
        let now = "2026-12-19T20:00:00Z".parse().unwrap();
        let data: Value =
            serde_json::from_str(include_str!("../../tests/ornekler/agy.json")).unwrap();
        assert_eq!(parse(&data, now).windows[0].used, Some(25.0));
        for v in [
            Value::Null,
            serde_json::json!({"status":"FAILURE"}),
            serde_json::json!({"status":"SUCCESS","command":{"name":"usage"},"num_turns":1}),
            serde_json::json!({"status":"SUCCESS","command":{"name":"other"}}),
        ] {
            assert!(parse(&v, now).windows.is_empty());
        }
    }
}
