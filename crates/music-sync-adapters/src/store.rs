use std::{
    fs::{File, OpenOptions, TryLockError},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use music_sync_app::{
    model::State,
    ports::{Error, Result, StateLock, Store},
};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use tokio::runtime::{Builder, Runtime};

pub struct SqliteStore {
    runtime: Runtime,
    pool: SqlitePool,
    dir: PathBuf,
}

/// How long a change waits for a running job to let go of the state.
const STATE_WAIT: Duration = Duration::from_secs(30);

impl SqliteStore {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir).map_err(|_| Error::Storage)?;
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|_| Error::Storage)?;
        let path = dir.join("catalog.sqlite");
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .map_err(|_| Error::Storage)?;
        let options = SqliteConnectOptions::new()
            .filename(path)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(5));
        let pool = runtime
            .block_on(
                SqlitePoolOptions::new()
                    .max_connections(2)
                    .connect_with(options),
            )
            .map_err(|_| Error::Storage)?;
        runtime.block_on(sqlx::query("CREATE TABLE IF NOT EXISTS catalog (id INTEGER PRIMARY KEY CHECK(id = 1), format INTEGER NOT NULL, snapshot TEXT NOT NULL)").execute(&pool)).map_err(|_| Error::Storage)?;
        Ok(Self {
            runtime,
            pool,
            dir: dir.to_owned(),
        })
    }

    fn lock_file(&self, name: &str) -> Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(self.dir.join(name))
            .map_err(|_| Error::Storage)
    }

    fn claim(&self, name: &str, wait: Duration) -> Result<Box<dyn StateLock>> {
        let file = self.lock_file(name)?;
        let deadline = Instant::now() + wait;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Box::new(Lock { _file: file })),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(TryLockError::WouldBlock) => return Err(Error::Busy),
                Err(_) => return Err(Error::Storage),
            }
        }
    }
}

struct Lock {
    _file: File,
}
impl StateLock for Lock {}

impl Store for SqliteStore {
    fn lock(&self) -> Result<Box<dyn StateLock>> {
        self.claim("state.lock", STATE_WAIT)
    }

    fn job_lock(&self) -> Result<Box<dyn StateLock>> {
        self.claim("sync.lock", Duration::ZERO)
    }

    fn load(&self) -> Result<State> {
        let row: Option<(i64, String)> = self
            .runtime
            .block_on(
                sqlx::query_as("SELECT format, snapshot FROM catalog WHERE id = 1")
                    .fetch_optional(&self.pool),
            )
            .map_err(|_| Error::Storage)?;
        match row {
            None => Ok(State::default()),
            Some((1, json)) => serde_json::from_str(&json).map_err(|_| Error::Storage),
            Some(_) => Err(Error::Storage),
        }
    }

    fn save(&self, state: &State) -> Result<()> {
        let snapshot = serde_json::to_string(state).map_err(|_| Error::Storage)?;
        self.runtime.block_on(sqlx::query("INSERT INTO catalog(id, format, snapshot) VALUES (1, 1, ?) ON CONFLICT(id) DO UPDATE SET snapshot = excluded.snapshot WHERE catalog.format = 1").bind(snapshot).execute(&self.pool)).map_err(|_| Error::Storage)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_snapshot_defaults_schedule_and_new_schedule_survives_reopen() {
        let root = tempfile::tempdir().unwrap();
        let store = SqliteStore::open(root.path()).unwrap();
        let mut value = serde_json::to_value(State::default()).unwrap();
        value.as_object_mut().unwrap().remove("schedule");
        store
            .runtime
            .block_on(
                sqlx::query("INSERT INTO catalog(id, format, snapshot) VALUES (1, 1, ?)")
                    .bind(value.to_string())
                    .execute(&store.pool),
            )
            .unwrap();
        let mut state = store.load().unwrap();
        assert!(state.schedule.is_none());
        state.schedule = Some(music_sync_app::model::Schedule {
            enabled: true,
            interval_seconds: 60,
            cron: None,
            next_run_at: Some("2000-01-01T00:00:00+00:00".into()),
        });
        store.save(&state).unwrap();
        drop(store);
        assert_eq!(
            SqliteStore::open(root.path())
                .unwrap()
                .load()
                .unwrap()
                .schedule,
            state.schedule
        );
    }

    #[test]
    fn saves_reopens_and_locks_separate_connections() {
        let root = tempfile::tempdir().unwrap();
        let first = SqliteStore::open(root.path()).unwrap();
        let second = SqliteStore::open(root.path()).unwrap();
        let job = first.job_lock().unwrap();
        assert!(matches!(second.job_lock(), Err(Error::Busy)));
        // A change waits for the state while a job runs and gets it once the job lets go.
        let lock = first.lock().unwrap();
        let waiting = std::thread::spawn(move || second.lock().map(drop).map(|()| second));
        std::thread::sleep(Duration::from_millis(50));
        drop(lock);
        let second = waiting.join().unwrap().unwrap();
        let state = State {
            next_id: 7,
            ..State::default()
        };
        first.save(&state).unwrap();
        assert_eq!(second.load().unwrap().next_id, 7);
        drop(job);
        drop(second);
        drop(first);
        assert_eq!(
            SqliteStore::open(root.path())
                .unwrap()
                .load()
                .unwrap()
                .next_id,
            7
        );
    }
}
