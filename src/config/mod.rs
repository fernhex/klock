pub mod models;

use chrono::NaiveDate;
use keyring::Entry;
use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{KlockError, Result};
use models::{AppConfig, HistoryStore, PendingEntry, PendingStore, Session};

pub fn config_path() -> PathBuf {
    dirs::home_dir()
        .expect("home dir not found")
        .join(".klock")
        .join("config.toml")
}

pub fn session_path() -> PathBuf {
    dirs::home_dir()
        .expect("home dir not found")
        .join(".klock")
        .join("session.toml")
}

pub fn state_path() -> PathBuf {
    dirs::home_dir()
        .expect("home dir not found")
        .join(".klock")
        .join("state.toml")
}

pub fn pending_path() -> PathBuf {
    dirs::home_dir()
        .expect("home dir not found")
        .join(".klock")
        .join("pending.toml")
}

pub fn history_path() -> PathBuf {
    dirs::home_dir()
        .expect("home dir not found")
        .join(".klock")
        .join("history.toml")
}

fn ensure_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    }
    Ok(())
}

/// Writes a temporary file next to `path` and renames it over `path`, so a crash leaves
/// the old file or the new one, never half of one.
fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    // A rename would replace a symlink (dotfiles repos) with a plain file.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let tmp = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let write = || {
        let mut file = File::create(&tmp)?;
        if let Ok(meta) = std::fs::metadata(&target) {
            file.set_permissions(meta.permissions())?;
        }
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, &target)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The lock is released when the returned file is dropped, or when the process ends.
fn open_lock(path: &Path) -> Result<File> {
    ensure_dir(path)?;
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| KlockError::ConfigError(format!("{}: {e}", path.display())))
}

/// Taken by anything that changes or pushes existing entries and worklogs: `pending
/// edit/remove/push` and `history edit/delete`. Fails at once if another klock has it.
/// `stop` doesn't need it, so a session can end while a push runs.
pub fn lock_push() -> Result<File> {
    lock_push_at(&pending_path().with_file_name("push.lock"))
}

fn lock_push_at(path: &Path) -> Result<File> {
    let file = open_lock(path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(KlockError::ConfigError(
            "Another klock is pushing or changing entries. Try again when it has finished."
                .to_string(),
        )),
        Err(TryLockError::Error(e)) => Err(KlockError::ConfigError(e.to_string())),
    }
}

pub fn load_config() -> Result<AppConfig> {
    let path = config_path();
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let content =
        std::fs::read_to_string(&path).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    toml::from_str(&content).map_err(|e| KlockError::ConfigError(e.to_string()))
}

pub fn save_config(config: &AppConfig) -> Result<()> {
    let path = config_path();
    ensure_dir(&path)?;
    let content =
        toml::to_string_pretty(config).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    write_atomic(&path, &content).map_err(|e| KlockError::ConfigError(e.to_string()))
}

pub fn load_session() -> Result<Option<Session>> {
    let path = session_path();
    if !path.exists() {
        return Ok(None);
    }
    let content =
        std::fs::read_to_string(&path).map_err(|e| KlockError::SessionError(e.to_string()))?;
    let session = toml::from_str(&content).map_err(|e| KlockError::SessionError(e.to_string()))?;
    Ok(Some(session))
}

pub fn save_session(session: &Session) -> Result<()> {
    let path = session_path();
    ensure_dir(&path)?;
    let content =
        toml::to_string_pretty(session).map_err(|e| KlockError::SessionError(e.to_string()))?;
    write_atomic(&path, &content).map_err(|e| KlockError::SessionError(e.to_string()))
}

pub fn clear_session() -> Result<()> {
    let path = session_path();
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| KlockError::SessionError(e.to_string()))?;
    }
    Ok(())
}

/// The day new sessions are logged on: the one from `klock set` if it was set today,
/// otherwise today. A date set for yesterday's catch-up must not catch later days too.
pub fn load_active_date() -> Result<NaiveDate> {
    let today = chrono::Local::now().date_naive();
    let path = state_path();
    if !path.exists() {
        return Ok(today);
    }
    let content =
        std::fs::read_to_string(&path).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    active_date_on(&content, today)
}

fn active_date_on(state: &str, today: NaiveDate) -> Result<NaiveDate> {
    let map: toml::Table =
        toml::from_str(state).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    let date = |key: &str| {
        map.get(key)
            .and_then(toml::Value::as_str)
            .map(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d"))
            .transpose()
            .map_err(|e| KlockError::ConfigError(format!("state.toml {key}: {e}")))
    };
    // Files from older versions have no `set_on`, so nobody knows how old the date is.
    if date("set_on")? != Some(today) {
        return Ok(today);
    }
    Ok(date("active_date")?.unwrap_or(today))
}

pub fn save_active_date(date: NaiveDate) -> Result<()> {
    let path = state_path();
    ensure_dir(&path)?;
    let content = state_toml(date, chrono::Local::now().date_naive());
    write_atomic(&path, &content).map_err(|e| KlockError::ConfigError(e.to_string()))
}

fn state_toml(date: NaiveDate, today: NaiveDate) -> String {
    format!("active_date = \"{date}\"\nset_on = \"{today}\"\n")
}

pub fn load_pending() -> Result<PendingStore> {
    load_pending_at(&pending_path())
}

fn load_pending_at(path: &Path) -> Result<PendingStore> {
    if !path.exists() {
        return Ok(PendingStore::default());
    }
    let content =
        std::fs::read_to_string(path).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    let mut store: PendingStore =
        toml::from_str(&content).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    for entry in &mut store.entries {
        if entry.clock_ids.is_empty() {
            if let Some(legacy) = entry.clock_id.take() {
                entry.clock_ids.push(legacy);
            }
        } else {
            entry.clock_id = None;
        }
    }
    Ok(store)
}

/// The only way to change `pending.toml`: reads it, applies `change` and writes it back
/// under a lock, so two klock processes can't overwrite each other. Nothing is written if
/// `change` fails. Keep `change` quick: no prompts and no network.
pub fn update_pending<T>(change: impl FnOnce(&mut PendingStore) -> Result<T>) -> Result<T> {
    update_pending_at(&pending_path(), change)
}

fn update_pending_at<T>(
    path: &Path,
    change: impl FnOnce(&mut PendingStore) -> Result<T>,
) -> Result<T> {
    let lock = open_lock(&path.with_file_name("pending.lock"))?;
    lock.lock()
        .map_err(|e| KlockError::ConfigError(e.to_string()))?;
    let mut store = load_pending_at(path)?;
    let out = change(&mut store)?;
    let content =
        toml::to_string_pretty(&store).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    write_atomic(path, &content).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    Ok(out)
}

pub fn append_pending(entry: PendingEntry) -> Result<u32> {
    update_pending(|store| Ok(push_entry(store, entry)))
}

fn push_entry(store: &mut PendingStore, mut entry: PendingEntry) -> u32 {
    let idx = store.next_idx.max(1);
    entry.idx = idx;
    store.next_idx = idx + 1;
    store.entries.push(entry);
    idx
}

pub fn load_history() -> Result<HistoryStore> {
    let path = history_path();
    if !path.exists() {
        return Ok(HistoryStore::default());
    }
    let content =
        std::fs::read_to_string(&path).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    toml::from_str(&content).map_err(|e| KlockError::ConfigError(format!("history.toml: {e}")))
}

pub fn save_history(store: &HistoryStore) -> Result<()> {
    let path = history_path();
    ensure_dir(&path)?;
    let content =
        toml::to_string_pretty(store).map_err(|e| KlockError::ConfigError(e.to_string()))?;
    write_atomic(&path, &content).map_err(|e| KlockError::ConfigError(e.to_string()))
}

pub fn store_credential(service: &str, account: &str, secret: &str) -> Result<()> {
    let entry = Entry::new(service, account).map_err(|e| KlockError::AuthError(e.to_string()))?;
    entry
        .set_password(secret)
        .map_err(|e| KlockError::AuthError(e.to_string()))
}

pub fn get_credential(service: &str, account: &str) -> Result<String> {
    let entry = Entry::new(service, account).map_err(|e| KlockError::AuthError(e.to_string()))?;
    entry.get_password().map_err(|_| {
        KlockError::AuthError(format!(
            "No credential found for {service}/{account}. Run `klock auth login` first."
        ))
    })
}

pub fn delete_credential(service: &str, account: &str) -> Result<()> {
    let entry = Entry::new(service, account).map_err(|e| KlockError::AuthError(e.to_string()))?;
    entry
        .delete_password()
        .map_err(|e: keyring::Error| KlockError::AuthError(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use models::{BoardConfig, BoardPlatform};

    #[test]
    fn test_config_roundtrip() {
        let mut config = AppConfig::default();
        config.boards.push(BoardConfig {
            id: "jira-test".to_string(),
            platform: BoardPlatform::Jira,
            base_url: "https://test.atlassian.net".to_string(),
            email: "test@example.com".to_string(),
            team_id: None,
        });
        let serialized = toml::to_string_pretty(&config).unwrap();
        let deserialized: AppConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(deserialized.boards.len(), 1);
        assert_eq!(deserialized.boards[0].id, "jira-test");
    }

    fn pending_entry() -> PendingEntry {
        PendingEntry {
            idx: 4,
            clock_ids: vec!["jira".into()],
            pushed_clock_ids: Vec::new(),
            clock_id: None,
            project_code: "JP".into(),
            platform_project_name: "Project".into(),
            task_id: "10001".into(),
            task_key: Some("JP-1".into()),
            task_title: "Task".into(),
            description: "Task".into(),
            date: NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
            start_time: Some("2300".into()),
            end_time: Some("0100".into()),
            hours: 2.0,
        }
    }

    #[test]
    fn history_ids_start_at_one_and_increase() {
        let mut store = HistoryStore::default();
        assert_eq!(store.record(&pending_entry(), "jira", "500".into()), 1);
        assert_eq!(store.record(&pending_entry(), "clockify", "abc".into()), 2);
        assert_eq!(store.next_id, 3);
        let r = store.get(2).unwrap();
        assert_eq!(r.clock_id, "clockify");
        assert_eq!(r.remote_id, "abc");
        assert_eq!(r.pending_idx, 4);
        assert_eq!(r.task_key.as_deref(), Some("JP-1"));
        assert!(store.get(3).is_none());
    }

    #[test]
    fn history_roundtrips_through_toml() {
        let mut store = HistoryStore::default();
        store.record(&pending_entry(), "jira", "500".into());
        let text = toml::to_string_pretty(&store).unwrap();
        let back: HistoryStore = toml::from_str(&text).unwrap();
        assert_eq!(back.records, store.records);
        assert_eq!(back.next_id, 2);
    }

    #[test]
    fn empty_history_file_parses() {
        let store: HistoryStore = toml::from_str("").unwrap();
        assert!(store.records.is_empty());
    }

    /// An empty directory of its own for each test.
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("klock-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_write_replaces_the_file_and_leaves_nothing_behind() {
        let dir = temp_dir("atomic");
        let path = dir.join("a.toml");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_keeps_symlinks_and_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("symlink");
        let real = dir.join("real.toml");
        let link = dir.join("link.toml");
        std::fs::write(&real, "one").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "two").unwrap();
        assert!(link.is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "two");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_updates_lose_nothing() {
        let dir = temp_dir("concurrent");
        let path = dir.join("pending.toml");
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..5 {
                        update_pending_at(&path, |st| Ok(push_entry(st, pending_entry()))).unwrap();
                    }
                });
            }
        });
        let ids: Vec<u32> = load_pending_at(&path)
            .unwrap()
            .entries
            .iter()
            .map(|e| e.idx)
            .collect();
        assert_eq!(ids, (1..=40).collect::<Vec<u32>>());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_update_writes_nothing() {
        let dir = temp_dir("failed");
        let path = dir.join("pending.toml");
        let result: Result<()> = update_pending_at(&path, |st| {
            push_entry(st, pending_entry());
            Err(KlockError::ConfigError("no".into()))
        });
        assert!(result.is_err());
        assert!(!path.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_one_push_at_a_time() {
        let dir = temp_dir("push-lock");
        let path = dir.join("push.lock");
        let first = lock_push_at(&path).unwrap();
        assert!(lock_push_at(&path).is_err());
        drop(first);
        assert!(lock_push_at(&path).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn active_date_lasts_only_for_the_day_it_was_set() {
        let day = |d| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let state = state_toml(day(8), day(10));
        assert_eq!(active_date_on(&state, day(10)).unwrap(), day(8));
        assert_eq!(active_date_on(&state, day(11)).unwrap(), day(11));
    }

    #[test]
    fn active_date_from_an_older_version_is_ignored() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let state = "active_date = \"2026-12-08\"\n";
        assert_eq!(active_date_on(state, today).unwrap(), today);
        assert!(active_date_on("set_on = \"nope\"", today).is_err());
    }
}
