use super::*;
use std::io::Write;

pub(super) fn contended(error: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    matches!(
        error
            .downcast_ref::<rusqlite::Error>()
            .and_then(|e| e.sqlite_error_code()),
        Some(DatabaseBusy | DatabaseLocked)
    )
}

pub(super) fn report(op: &str, run: Option<i64>, error: &anyhow::Error) {
    let path = root().join("worker-history.log");
    if path.metadata().is_ok_and(|m| m.len() > 1024 * 1024) {
        let _ = fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let code = error
            .downcast_ref::<rusqlite::Error>()
            .and_then(|e| e.sqlite_error())
            .map(|e| e.extended_code);
        let _ = writeln!(
            file,
            "{} pid={} thread={:?} run={run:?} {op} sqlite={code:?} {error:#}",
            Utc::now(),
            std::process::id(),
            thread::current().id()
        );
    }
}

pub(super) fn heartbeat(c: &Connection, last: &mut i64) -> Result<()> {
    let time = now();
    if time != *last {
        put(c, "beat", &time.to_string()).context("write heartbeat")?;
        *last = time;
    }
    Ok(())
}

pub(super) fn require_running(c: &Connection, id: i64) -> Result<()> {
    let state: String = c
        .query_row("SELECT status FROM runs WHERE id=?", [id], |r| r.get(0))
        .context("read deploy status")?;
    ensure!(state == "Running", "{state}");
    Ok(())
}

pub(super) fn write_lines(c: &Connection, id: i64, step: &str, lines: &[String]) -> Result<()> {
    let time = Utc::now().timestamp_millis();
    let tx = c.unchecked_transaction()?;
    {
        let mut stmt = tx.prepare_cached("INSERT INTO logs(run,step,line,t) VALUES(?,?,?,?)")?;
        for line in lines {
            stmt.execute(params![id, step, line, time])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeat_recovers_after_writer_contention() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.db");
        let c = Connection::open(&path)?;
        c.execute_batch("PRAGMA journal_mode=WAL;CREATE TABLE kv(k TEXT PRIMARY KEY,v TEXT);CREATE TABLE runs(id INTEGER,status TEXT);INSERT INTO runs VALUES(1,'Running')")?;
        c.busy_timeout(Duration::from_millis(10))?;
        let writer = Connection::open(path)?;
        writer.execute_batch("BEGIN IMMEDIATE")?;
        let mut last = 0;
        assert!(contended(&heartbeat(&c, &mut last).unwrap_err()));
        assert_eq!(last, 0);
        writer.execute_batch("ROLLBACK")?;
        heartbeat(&c, &mut last)?;
        assert!(last > 0);
        require_running(&c, 1)?;
        c.execute_batch("UPDATE runs SET status='Interrupted'")?;
        assert_eq!(
            require_running(&c, 1).unwrap_err().to_string(),
            "Interrupted"
        );
        Ok(())
    }

    #[test]
    fn batch_preserves_order_and_rolls_back_on_failure() -> Result<()> {
        let c = Connection::open_in_memory()?;
        c.execute_batch("CREATE TABLE logs(run,step,line TEXT UNIQUE,t)")?;
        write_lines(&c, 1, "build", &["a".into(), "b".into()])?;
        assert!(write_lines(&c, 1, "build", &["c".into(), "a".into()]).is_err());
        assert_eq!(
            c.query_row(
                "SELECT group_concat(line,'') FROM (SELECT line FROM logs ORDER BY rowid)",
                [],
                |r| r.get::<_, String>(0)
            )?,
            "ab"
        );
        Ok(())
    }
}
