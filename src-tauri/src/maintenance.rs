use super::*;
use std::process::Stdio;

pub fn paused(c: &Connection) -> bool {
    get(c, "pause")
        .split_once('-')
        .and_then(|(t, _)| t.parse::<i64>().ok())
        .is_some_and(|deadline| deadline > now())
}
pub fn integrity(c: &Connection) -> Result<()> {
    ensure!(
        c.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? == "ok",
        "Database integrity check failed"
    );
    c.prepare("SELECT id,v FROM runs")?;
    Ok(())
}
pub fn idle(c: &Connection, job: impl FnOnce() -> Result<()>) -> Result<V> {
    let token = format!("{}-{}", now() + 3600, uid());
    c.execute_batch("BEGIN IMMEDIATE")?;
    ensure!(!paused(c), "Another operation is active");
    put(c, "pause", &token)?;
    c.execute_batch("COMMIT")?;
    let result = (|| {
        for _ in 0..6800 {
            ensure!(
                now() - get(c, "beat").parse::<i64>().unwrap_or_default() < 25,
                "Worker is offline"
            );
            if get(c, "idle") == token {
                return job();
            }
            thread::sleep(Duration::from_millis(500));
        }
        bail!("Deployment is still active. Please retry later.")
    })();
    if result.is_err() {
        put(c, "pause", "")?;
    }
    result?;
    Ok(V::Null)
}
pub fn ps(script: &str) -> Command {
    let mut proc = cmd(&format!(
        r"{}\System32\WindowsPowerShell\v1.0\powershell.exe",
        std::env::var("SystemRoot").unwrap()
    ));
    proc.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ]);
    proc
}
fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    if !src.exists() {
        return Ok(());
    }
    ensure!(!dst.exists(), "Existing destination {}", dst.display());
    for f in walkdir::WalkDir::new(src).follow_root_links(false) {
        let f = f?;
        let to = dst.join(f.path().strip_prefix(src)?);
        if f.file_type().is_dir() {
            fs::create_dir(&to)?;
        } else if f.file_type().is_file() {
            fs::copy(f.path(), to)?;
        } else {
            bail!("Cannot migrate link {}", f.path().display())
        }
    }
    Ok(())
}
fn transfer(c: &Connection, src: &Path, dst: &Path, allowed: &[V], tag: &str) -> Result<()> {
    let file = dst.join("runner.db");
    ensure!(!file.try_exists()?, "Service data already exists");
    integrity(c)?;
    c.execute(
        "VACUUM INTO ?",
        [file.to_str().context("Invalid location")?],
    )?;
    let to = Connection::open(&file)?;
    to.execute_batch("PRAGMA secure_delete=ON;BEGIN IMMEDIATE")?;
    for mut v in list(&to, "")? {
        let permit = allowed.contains(&v["id"]);
        if v["encrypted"].is_array() {
            if permit {
                let clear = host::crypt(
                    &serde_json::from_value::<Vec<u8>>(v["encrypted"].clone())?,
                    false,
                )?;
                v["encrypted"] = json!(host::crypt_scope(&clear, true, true)?);
            } else if v["kind"] == "secret" {
                to.execute("DELETE FROM data WHERE id=?", [s(&v, "id")])?;
                continue;
            } else {
                v.as_object_mut().unwrap().remove("encrypted");
            }
        }
        if matches!(s(&v, "kind"), "server" | "project") {
            for key in ["key", "gitKey", "known", "gitKnown"] {
                let from = s(&v, key);
                if !permit {
                    v.as_object_mut().unwrap().remove(key);
                    continue;
                }
                let fallback =
                    PathBuf::from(std::env::var("USERPROFILE")?).join(".ssh/known_hosts");
                let source = if ((key == "known" && v["kind"] == "server")
                    || (key == "gitKnown" && v["kind"] == "project"))
                    && from.is_empty()
                    && fallback.is_file()
                {
                    fallback
                } else if !from.is_empty() {
                    PathBuf::from(from)
                } else {
                    continue;
                };
                let folder = dst.join("credentials");
                fs::create_dir_all(&folder)?;
                let dest = folder.join(uid());
                ensure!(
                    fs::symlink_metadata(&source)?.is_file(),
                    "Invalid credential path"
                );
                fs::copy(&source, &dest)?;
                v[key] = json!(dest);
            }
            if v["kind"] == "server" && !permit {
                v["disabled"] = json!(true);
            }
        }
        if let Ok(rel) = Path::new(s(&v, "path")).strip_prefix(src) {
            v["path"] = json!(dst.join(rel));
        }
        save(&to, &v)?;
    }
    for dir in ["runs", "runtimes", "examples"] {
        copy_tree(&src.join(dir), &dst.join(dir))?;
    }
    to.execute("UPDATE runs SET v=json_set(v,'$.archive',replace(json_extract(v,'$.archive'),?,?)) WHERE json_type(v,'$.archive')='text'",params![src.to_string_lossy(),dst.to_string_lossy()])?;
    put(&to, "pause", "")?;
    put(&to, "migration", tag)?;
    put(&to, "beat", "0")?;
    to.execute_batch("COMMIT;VACUUM")?;
    integrity(&to)
}
pub fn probe(c: &Connection) -> Result<()> {
    let tag = get(c, "migration");
    if tag.is_empty() {
        return Ok(());
    }
    let mut failed = vec![];
    for v in list(c, "")? {
        let ok = match s(&v, "kind") {
            "server" => v["disabled"] != true && remote::test(&v).is_ok(),
            "project" if v["source"] == "Git Remote" => runner::remote_head(&v).is_ok(),
            "project" => fs::read_dir(s(&v, "path")).is_ok(),
            "runtime" => fs::File::open(s(&v, "path")).is_ok(),
            _ => true,
        };
        if !ok {
            failed.push(s(&v, "name").to_owned())
        }
    }
    if !failed.is_empty() {
        c.execute(
            "update data set v=json_set(v,'$.policy','Pending Setup') where kind='workflow'",
            [],
        )?;
        c.execute("update runs set status='Interrupted' where status in ('Pending','Queued','Checking','Restoring')",[])?;
    }
    put(
        c,
        "serviceCheck",
        &if failed.is_empty() {
            "Service access verified".into()
        } else {
            format!(
                "Review service access before enabling workflows: {}",
                failed.join(", ")
            )
        },
    )?;
    put(c, "migration", "")?;
    fs::write(root().join(format!("online-{tag}")), "ok")?;
    Ok(())
}
pub fn migrate(c: &Connection, a: &V) -> Result<V> {
    ensure!(
        std::env::var_os("DEPLOY_RUNNER_DATA").is_none()
            && !root().join("installed").exists()
            && a["confirm"] == true,
        "Confirm migration from desktop mode"
    );
    let dst = PathBuf::from(std::env::var("ProgramData")?).join("DeployRunner");
    ensure!(
        !dst.join("runner.db").exists(),
        "Existing service database preserved. Do not overwrite it."
    );
    let choices = a["allow"].as_array().context("Select credentials")?;
    idle(c, || {
        let tag = uid();
        let mut job=ps(r#"$ErrorActionPreference='Stop'
 $argsForInstall=@{Executable=$env:DR_BINARY;Operator=[Security.Principal.WindowsIdentity]::GetCurrent().Name;MigrationId=$env:DR_ID}
 $json=($argsForInstall|ConvertTo-Json -Compress).Replace("'","''")
 $code="& { $env:DR_INSTALL } -Executable ('$json'|ConvertFrom-Json).Executable -Operator ('$json'|ConvertFrom-Json).Operator -MigrationId ('$json'|ConvertFrom-Json).MigrationId"
 $encoded=[Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
 $proc=Start-Process -FilePath "$PSHOME\powershell.exe" -ArgumentList "-NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand $encoded" -WindowStyle Hidden -Wait -PassThru -Verb RunAs
 exit $proc.ExitCode"#).env("DR_INSTALL",include_str!("../../scripts/install-service.ps1").replace("#Requires -RunAsAdministrator","")).env("DR_ID",&tag).env("DR_BINARY",std::env::current_exe()?).stdin(Stdio::null()).spawn()?;
        while !dst.join(format!("ready-{tag}")).exists() {
            ensure!(
                job.try_wait()?.is_none(),
                "Service setup cancelled or failed. Desktop data retained."
            );
            thread::sleep(Duration::from_millis(350));
        }
        if let Err(e) = transfer(c, &root(), &dst, choices, &tag) {
            fs::write(dst.join(format!("abort-{tag}")), "abort")?;
            job.wait()?;
            return Err(e);
        }
        fs::write(dst.join(format!("done-{tag}")), "ready")?;
        ensure!(
            job.wait()?.success() && dst.join(format!("online-{tag}")).exists(),
            "Service startup failed. Desktop data retained."
        );
        put(c, "pause", "")?;
        cmd(&std::env::current_exe()?.to_string_lossy()).spawn()?;
        Ok(())
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_must_acknowledge_before_update() -> Result<()> {
        let path = std::env::temp_dir().join(uid());
        let c = Connection::open(&path)?;
        c.execute_batch("create table kv(k text primary key,v text)")?;
        put(&c, "beat", &now().to_string())?;
        let reader = Connection::open(&path)?;
        let t = thread::spawn(move || {
            for _ in 0..50 {
                if paused(&reader) {
                    thread::sleep(Duration::from_millis(150));
                    put(&reader, "idle", &get(&reader, "pause")).unwrap();
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        let mut called = false;
        let result = idle(&c, || {
            called = true;
            assert_eq!(get(&c, "pause"), get(&c, "idle"));
            bail!("simulate failure")
        });
        t.join().unwrap();
        assert!(result.is_err() && called && !paused(&c));
        drop(c);
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn migration_from_fixture() -> Result<()> {
        let Some(source) = std::env::var_os("RUNNER_MIGRATION_FIXTURE") else {
            return Ok(());
        };
        let src = PathBuf::from(source);
        let dst = std::env::temp_dir().join(uid());
        fs::create_dir(&dst)?;
        let c = Connection::open_with_flags(
            src.join("runner.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        transfer(&c, &src, &dst, &[], "fixture")?;
        let new = Connection::open(dst.join("runner.db"))?;
        for sql in [
            "select count(*) from runs",
            "select count(*) from logs",
            "select count(*) from data where kind='project'",
        ] {
            let before = c.query_row(sql, [], |r| r.get::<_, i64>(0))?;
            assert!(before > 0);
            assert_eq!(before, new.query_row(sql, [], |r| r.get::<_, i64>(0))?);
        }
        assert_eq!(status(&new, 1), status(&c, 1));
        if src.join("runs/1/snapshot").exists() {
            assert!(dst.join("runs/1/snapshot").exists());
        }
        drop(new);
        fs::remove_dir_all(dst)?;
        Ok(())
    }
    #[test]
    fn migration_preserves_history_and_scopes_credentials() -> Result<()> {
        let a = std::env::temp_dir().join(uid());
        let b = a.join("destination");
        fs::create_dir_all(&b)?;
        let c = Connection::open_in_memory()?;
        c.execute_batch("create table data(id text primary key,kind text,v text);create table runs(id integer,v text);create table logs(run integer,line text);create table kv(k text primary key,v text);insert into runs values(1,'{}');insert into logs values(1,'ok')")?;
        for id in ["keep", "omit"] {
            save(
                &c,
                &json!({"kind":"server","id":id,"encrypted":host::crypt_scope(b"test-only",true,false)?}),
            )?;
        }
        transfer(&c, &a, &b, &[json!("keep")], "test")?;
        let migrated = Connection::open(b.join("runner.db"))?;
        let blob: Vec<u8> = serde_json::from_value(one(&migrated, "keep")?["encrypted"].clone())?;
        assert_eq!(host::crypt_scope(&blob, false, true)?, b"test-only");
        assert!(one(&migrated, "omit")?["encrypted"].is_null());
        assert_eq!(
            migrated.query_row("select line from logs where run=1", [], |r| r
                .get::<_, String>(0))?,
            "ok"
        );
        drop(migrated);
        fs::remove_dir_all(a)?;
        Ok(())
    }
}
