use crate::{
    Event, Events, i18n,
    model::{Snapshot, Time},
    providers,
    storage::{Config, History, InvalidConfig, Notices, Storage},
    sys,
};
use std::{sync::mpsc, thread, time::SystemTime};

// The Explorer child window shares its input queue with Explorer. All persistent
// storage, registry configuration and shell launches after attachment run here.
// Provider detection and fetching use separate workers so slow PATH/network
// access cannot delay the UI or serialize independent provider requests.
pub struct Loaded {
    pub config: Config,
    pub providers: Vec<Box<dyn providers::Provider>>,
}
impl Loaded {
    pub fn new(mut config: Config) -> Self {
        config.windows_ile_baslat = sys::autostart_enabled();
        let providers = providers::sources(&config);
        Self { config, providers }
    }
}
pub enum Reply {
    Config {
        reload: bool,
        result: Result<Option<Box<Loaded>>, bool>,
    },
    History(Vec<History>),
    Notices(i18n::Lang, Vec<String>),
}
pub enum Change {
    Notices(bool),
    Auto(bool),
    Widget(bool),
    WidgetPool(String, bool, Vec<String>),
    TrayPool(String, bool, Vec<String>),
    Interval(u32),
    Language(String),
}
impl Change {
    fn apply(self, c: &mut Config, store: &Storage) {
        fn select(keys: &mut Vec<String>, key: String, on: bool) {
            if on {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            } else {
                keys.retain(|k| k != &key);
            }
        }
        match self {
            Self::Notices(on) => c.bildirimler = on,
            Self::Auto(on) => {
                if sys::set_autostart(on).is_ok() {
                    c.windows_ile_baslat = on;
                } else {
                    store.log("Windows başlangıç kaydı değiştirilemedi");
                }
            }
            Self::Widget(on) => c.gorev_cubugu = on,
            Self::WidgetPool(key, on, selected) => {
                if c.gorev_cubugu_havuzlar.is_empty() {
                    c.gorev_cubugu_havuzlar = selected.clone();
                }
                if on || selected.len() > 1 {
                    select(&mut c.gorev_cubugu_havuzlar, key, on);
                }
            }
            Self::TrayPool(key, on, selected) => {
                if !c.gorev_cubugu && c.tepside.is_empty() {
                    c.tepside = selected;
                }
                select(&mut c.tepside, key, on);
            }
            Self::Interval(n) => c.aralik_dk = n,
            Self::Language(lang) => c.dil = lang,
        }
    }
}

enum Job {
    Reload,
    Change(Change),
    Log(String),
    Append(Snapshot, Time),
    Notices(Notices, i18n::Lang, Vec<String>),
    Prune(Time),
    OpenSettings,
}
pub struct Worker(mpsc::Sender<Job>);

fn processed_config_error(error: &anyhow::Error) -> bool {
    error.downcast_ref::<InvalidConfig>().is_some()
}

impl Worker {
    pub fn start(
        store: Storage,
        mut modified: Option<SystemTime>,
        mut last_prune: chrono::NaiveDate,
        events: Events,
    ) -> (Self, thread::JoinHandle<()>) {
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                match job {
                    Job::Reload => {
                        let observed = store.config_modified();
                        let result = if observed == modified {
                            Ok(None)
                        } else {
                            match store.reload_config() {
                                Ok(c) => {
                                    modified = store.config_modified();
                                    Ok(Some(Box::new(Loaded::new(c))))
                                }
                                Err(e) => {
                                    let invalid = processed_config_error(&e);
                                    if invalid {
                                        modified = observed;
                                        store.log(
                                            "Ayarlar okunamadı; son geçerli ayarlar kullanılıyor",
                                        );
                                    } else {
                                        store.log("Ayarlar yeniden yüklenemedi");
                                    }
                                    Err(invalid)
                                }
                            }
                        };
                        events.send(Event::Io(Reply::Config {
                            reload: true,
                            result,
                        }));
                    }
                    Job::Change(change) => {
                        let previous_autostart = sys::autostart_enabled();
                        let result = match store.change_config(|c| change.apply(c, &store)) {
                            Ok(c) => {
                                modified = store.config_modified();
                                Ok(Some(Box::new(Loaded::new(c))))
                            }
                            Err(e) => {
                                if previous_autostart != sys::autostart_enabled() {
                                    let _ = sys::set_autostart(previous_autostart);
                                }
                                let invalid = processed_config_error(&e);
                                if invalid {
                                    modified = store.config_modified();
                                }
                                store.log("Ayarlar kaydedilemedi");
                                Err(invalid)
                            }
                        };
                        events.send(Event::Io(Reply::Config {
                            reload: false,
                            result,
                        }));
                    }
                    Job::Log(message) => store.log(&message),
                    Job::Append(snapshot, now) => match store.append(&snapshot, now) {
                        Ok(entries) => {
                            events.send(Event::Io(Reply::History(entries)));
                        }
                        Err(_) => store.log("Geçmiş kaydedilemedi"),
                    },
                    Job::Notices(notices, lang, messages) => {
                        if store.save_notices(&notices).is_ok() {
                            events.send(Event::Io(Reply::Notices(lang, messages)));
                        } else {
                            store.log("Bildirim durumu kaydedilemedi");
                        }
                    }
                    Job::Prune(now) => {
                        if last_prune != now.date_naive() && store.prune(now).is_ok() {
                            last_prune = now.date_naive();
                        }
                    }
                    Job::OpenSettings => {
                        let path = store.settings();
                        // Shell execution can wait for an editor/COM server; do not delay the writer.
                        thread::spawn(move || sys::open_path(&path));
                    }
                }
            }
        });
        (Self(tx), handle)
    }
    fn send(&self, job: Job) {
        let _ = self.0.send(job);
    }
    pub fn reload(&self) {
        self.send(Job::Reload);
    }
    pub fn change(&self, change: Change) {
        self.send(Job::Change(change));
    }
    pub fn log(&self, message: &str) {
        self.send(Job::Log(message.into()));
    }
    pub fn append(&self, snapshot: Snapshot, now: Time) {
        self.send(Job::Append(snapshot, now));
    }
    pub fn save_notices(&self, notices: Notices, lang: i18n::Lang, messages: Vec<String>) {
        self.send(Job::Notices(notices, lang, messages));
    }
    pub fn prune(&self, now: Time) {
        self.send(Job::Prune(now));
    }
    pub fn open_settings(&self) {
        self.send(Job::OpenSettings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transient_config_error_is_retried() {
        assert!(processed_config_error(&InvalidConfig.into()));
        assert!(!processed_config_error(
            &std::io::Error::new(std::io::ErrorKind::PermissionDenied, "locked").into()
        ));
    }
}
