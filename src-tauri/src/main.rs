#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use anyhow::{bail, ensure, Context, Result};
use chrono::{Local, Utc};
use rusqlite::{params, Connection};
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};
mod desktop;
mod host;
mod maintenance;
mod mcp;
mod release;
mod remote;
mod runner;
mod schema;
mod setup;
mod updates;
use schema::*;
fn now() -> i64 {
    Utc::now().timestamp()
}
fn uid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn hash(b: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(b.as_ref()))
}
fn s<'a>(v: &'a V, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn cmd(bin: &str) -> Command {
    let mut c = Command::new(bin);
    c.creation_flags(0x08000000);
    c
}
fn output(c: &mut Command) -> Result<String> {
    let o = c.output()?;
    ensure!(
        o.status.success(),
        "{}",
        String::from_utf8_lossy(&o.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_owned())
}
fn root() -> PathBuf {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        if let Ok(p) = std::env::var("DEPLOY_RUNNER_DATA") {
            return p.into();
        }
        let machine = PathBuf::from(std::env::var("ProgramData").unwrap()).join("DeployRunner");
        if machine.join("installed").exists() {
            machine
        } else {
            PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("DeployRunner")
        }
    })
    .clone()
}
fn db() -> Result<Connection> {
    fs::create_dir_all(root())?;
    let c = Connection::open(root().join("runner.db"))?;
    c.busy_timeout(Duration::from_secs(8))?;
    Ok(c)
}
fn init() -> Result<()> {
    db()?.execute_batch("PRAGMA journal_mode=WAL;
 CREATE TABLE IF NOT EXISTS data(id TEXT PRIMARY KEY,kind TEXT,v TEXT);
 CREATE TABLE IF NOT EXISTS runs(id INTEGER PRIMARY KEY AUTOINCREMENT,w TEXT,status TEXT,v TEXT,created INTEGER);
 CREATE TABLE IF NOT EXISTS logs(id INTEGER PRIMARY KEY,run INTEGER,step TEXT,line TEXT,t INTEGER);
 CREATE INDEX IF NOT EXISTS logs_run ON logs(run,id);
 CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY,v TEXT);")?;
    Ok(())
}
fn get(c: &Connection, key: &str) -> String {
    c.query_row("select v from kv where k=?", [key], |r| r.get(0))
        .unwrap_or_default()
}
fn put(c: &Connection, k: &str, v: &str) -> Result<()> {
    c.execute("insert or replace into kv values(?,?)", [k, v])?;
    Ok(())
}
fn list(c: &Connection, kind: &str) -> Result<Vec<V>> {
    let mut q = c.prepare("select v from data where kind=? or ?='' order by rowid")?;
    let rows = q.query_map([kind, kind], |r| r.get::<_, String>(0))?;
    rows.map(|x| Ok(serde_json::from_str(&x?)?)).collect()
}
fn one(c: &Connection, id: &str) -> Result<V> {
    Ok(serde_json::from_str(
        &c.query_row("select v from data where id=?", [id], |r| {
            r.get::<_, String>(0)
        })
        .context("Item tidak ditemukan")?,
    )?)
}
fn save(c: &Connection, v: &V) -> Result<()> {
    c.execute(
        "insert into data values(?,?,?) on conflict(id) do update set v=excluded.v",
        params![s(v, "id"), s(v, "kind"), v.to_string()],
    )?;
    Ok(())
}
fn run(c: &Connection, id: i64) -> Result<V> {
    Ok(serde_json::from_str(&c.query_row(
        "select v from runs where id=?",
        [id],
        |r| r.get::<_, String>(0),
    )?)?)
}
fn status(c: &Connection, id: i64) -> String {
    c.query_row("select status from runs where id=?", [id], |r| r.get(0))
        .unwrap_or_default()
}
fn change(c: &Connection, id: i64, from: &str, to: &str) -> Result<bool> {
    Ok(c.execute(
        "update runs set status=? where id=? and status=?",
        params![to, id, from],
    )? == 1)
}
fn log(c: &Connection, id: i64, step: &str, line: &str) {
    let _ = c.execute(
        "insert into logs(run,step,line,t) values(?,?,?,?)",
        params![id, step, line, Utc::now().timestamp_millis()],
    );
}
fn scan(c: &Connection, p: &V) -> Result<()> {
    let path = Path::new(s(p, "path")).join(".deploy/workflows");
    let entries = fs::read_dir(&path).context("Folder .deploy/workflows belum tersedia")?;
    let mut seen = vec![];
    for e in entries {
        let e = e?;
        let f = e.file_name().to_string_lossy().to_string();
        if !f.ends_with(".yml") && !f.ends_with(".yaml") {
            continue;
        }
        let id = format!("{}:{f}", s(p, "id"));
        let raw = fs::read_to_string(e.path())?;
        let mut item = one(c, &id).unwrap_or(
            json!({"id":id,"kind":"workflow","project":p["id"],"file":f,"policy":"Pending Setup"}),
        );
        item["raw"] = json!(raw);
        item["name"] = json!(f);
        item["error"] = V::Null;
        item["missing"] = json!(false);
        match parse(&raw) {
            Ok(w) => {
                item["name"] = json!(w.name);
                item["environment"] = json!(w.environment);
                item["count"] = json!(w.steps.len());
                item["scripted"] = json!(w.deployment.strategy == "scripted");
            }
            Err(e) => item["error"] = json!(e.to_string()),
        }
        save(c, &item)?;
        seen.push(id);
    }
    for mut w in list(c, "workflow")? {
        if w["project"] == p["id"] && !seen.iter().any(|id| id == s(&w, "id")) {
            w["missing"] = json!(true);
            w["policy"] = json!("Pending Setup");
            save(c, &w)?
        }
    }
    Ok(())
}
fn request(mut a: V) -> Result<V> {
    let c = db()?;
    if !matches!(s(&a, "op"), "state" | "logs" | "snapshot" | "checkUpdate") {
        ensure!(
            !maintenance::paused(&c),
            "Maintenance in progress. Reopen the application after completion."
        );
    }
    let id = a["id"].as_i64().unwrap_or(0);
    match s(&a, "op").to_owned().as_str() {
        "migrate" => return maintenance::migrate(&c, &a),
        "checkUpdate" => return updates::check(),
        "update" => return updates::install(&c),
        "inspect" => return setup::inspect(&a),
        "browse" => return setup::browse(&c, &a),
        "writeWorkflow" => return setup::write(&c, &a),
        "validate" => {
            parse(s(&a, "raw"))?;
        }
        "resolve" => return runner::resolve(&c, &a),
        "example" => {
            let path = root().join("examples").join(uid());
            let dest = path.join(".deploy/workflows");
            fs::create_dir_all(&dest)?;
            fs::write(
                dest.join("check.yml"),
                include_str!("../../examples/hello/.deploy/workflows/check.yml"),
            )?;
            return request(
                json!({"op":"save","item":{"name":"Hello Runner","kind":"project","source":"Local Folder","path":path}}),
            );
        }
        "snapshot" => {
            let r = run(&c, id)?;
            return Ok(json!(runner::yaml(id, &one(&c, s(&r, "workflow"))?)?));
        }
        "state" => {
            let mut data = list(&c, "")?;
            for v in &mut data {
                let encrypted = v.as_object_mut().unwrap().remove("encrypted");
                if v["kind"] == "workflow" {
                    v["needsSetup"] = json!(v["policy"] == "Pending Setup");
                    v["requireApproval"] = json!(v["policy"] != "Auto Trust");
                    v.as_object_mut().unwrap().remove("policy");
                }
                if v["kind"] == "server" {
                    v["savedPassword"] = json!(encrypted.is_some());
                }
            }
            let mut q =
                c.prepare("select id,status,v,created from runs order by id desc limit 300")?;
            let rows = q
                .query_map([], |r| {
                    let mut v: V = serde_json::from_str(&r.get::<_, String>(2)?).unwrap();
                    v["id"] = json!(r.get::<_, i64>(0)?);
                    v["status"] = json!(r.get::<_, String>(1)?);
                    v["created"] = json!(r.get::<_, i64>(3)?);
                    Ok(v)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            return Ok(
                json!({"serviceCheck":get(&c,"serviceCheck"),"version":env!("CARGO_PKG_VERSION"),"items":data,"runs":rows,"online":now()-get(&c,"beat").parse::<i64>().unwrap_or(0)<8,"service":root().join("installed").exists(),"directory":root()}),
            );
        }
        "logs" => {
            let mut q = c.prepare(
                "select id,step,line,t from logs where run=? and id>? order by id limit 2000",
            )?;
            let rows=q.query_map([id,a["after"].as_i64().unwrap_or(0)],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"step":r.get::<_,String>(1)?,"line":r.get::<_,String>(2)?,"t":r.get::<_,i64>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
            return Ok(json!(rows));
        }
        "save" => {
            let v = &mut a["item"];
            if s(v, "id").is_empty() {
                v["id"] = json!(uid())
            }
            let kind = s(v, "kind").to_owned();
            ensure!(
                matches!(
                    kind.as_str(),
                    "project" | "server" | "env" | "runtime" | "secret" | "variable"
                ),
                "Tipe salah"
            );
            ensure!(!s(v, "name").trim().is_empty(), "Nama wajib diisi");
            if kind == "project" {
                ensure!(Path::new(s(v, "path")).is_dir(), "Folder tidak ditemukan");
                if s(v, "source") == "Git Remote" && s(v, "remote").is_empty() {
                    v["remote"] = json!(output(cmd("git").args([
                        "-C",
                        s(v, "path"),
                        "remote",
                        "get-url",
                        "origin"
                    ]))?)
                }
                if v["source"] == "Git Remote" {
                    let url = s(v, "remote");
                    ensure!(
                        !url.starts_with('-')
                            && !url.contains("::")
                            && !url.contains(['\n', '\r'])
                            && (url.starts_with("ssh://")
                                || url.starts_with("git@")
                                || (url.starts_with("https://") && !url.contains('@'))),
                        "Gunakan alamat SSH atau HTTPS tanpa token"
                    );
                }
                if let Ok(old) = one(&c, s(v, "id")) {
                    if ["source", "path", "branch", "remote", "localYaml"]
                        .iter()
                        .any(|k| old[*k] != v[*k])
                    {
                        c.execute("update data set v=json_set(v,'$.policy','Pending Setup') where kind='workflow' and json_extract(v,'$.project')=?",[s(v,"id")])?;
                    }
                }
            }
            if kind == "secret" {
                let val = v
                    .as_object_mut()
                    .unwrap()
                    .remove("value")
                    .context("Secret kosong")?;
                ensure!(!val.as_str().unwrap_or("").is_empty(), "Secret kosong");
                v["encrypted"] = json!(host::crypt(val.as_str().unwrap().as_bytes(), true)?);
            }
            if kind == "env" {
                remote::path(s(v, "path"))?;
            }
            if kind == "runtime" {
                ensure!(
                    Path::new(s(v, "path")).is_file(),
                    "Executable tidak ditemukan"
                );
                if v["default"] == true {
                    c.execute("update data set v=json_set(v,'$.default',json('false')) where kind='runtime' and json_extract(v,'$.name')=?",[s(v,"name")])?;
                }
            }
            if kind == "server" {
                remote::session(&c, v)?;
            }
            save(&c, v)?;
            if kind == "project" {
                if Path::new(s(v, "path")).join(".deploy/workflows").exists() {
                    scan(&c, v)?
                }
            }
            return Ok(v["id"].clone());
        }
        "scan" => scan(&c, &one(&c, s(&a, "key"))?)?,
        "pollInterval" => {
            c.execute_batch("BEGIN IMMEDIATE")?;
            let mut w = one(&c, s(&a, "key"))?;
            ensure!(
                w["kind"] == "workflow" && w["missing"] != true,
                "Workflow unavailable"
            );
            let p = one(&c, s(&w, "project"))?;
            let git = parse(s(&w, "raw"))?
                .on
                .git
                .context("Enable Git monitoring first")?;
            ensure!(p["source"] == "Git Remote", "Git Remote required");
            w["pollSeconds"] = a.get("seconds").context("Missing interval")?.clone();
            runner::poll_seconds(&w, &git)?;
            save(&c, &w)?;
            c.execute_batch("COMMIT")?;
        }
        "setApproval" => {
            let required = a["required"]
                .as_bool()
                .context("Choose whether to require approval")?;
            c.execute_batch("BEGIN IMMEDIATE")?;
            let mut w = one(&c, s(&a, "key"))?;
            ensure!(
                w["kind"] == "workflow"
                    && w["error"].is_null()
                    && w["missing"] != true
                    && w["policy"] != "Pending Setup",
                "Review and save the workflow first"
            );
            w["policy"] = json!(if required {
                "Manual Approval"
            } else {
                "Auto Trust"
            });
            save(&c, &w)?;
            c.execute_batch("COMMIT")?;
        }
        "remove" => {
            c.execute(
                "delete from data where id=? or json_extract(v,'$.project')=?",
                [s(&a, "key"), s(&a, "key")],
            )?;
        }
        "queue" | "preview" => {
            return Ok(json!(runner::queue(
                &c,
                &one(&c, s(&a, "key"))?,
                if a["op"] == "preview" {
                    "Build only"
                } else {
                    "Manual"
                },
                None
            )?))
        }
        "redeploy" => {
            let r = run(&c, id)?;
            ensure!(
                r["trigger"] != "Build only",
                "Preview tidak boleh dijadikan deployment"
            );
            return Ok(json!(runner::queue(
                &c,
                &one(&c, s(&r, "workflow"))?,
                "Redeploy",
                Some(id)
            )?));
        }
        "cancel" => {
            c.execute("update runs set status='Cancelled' where id=? and status in ('Pending','Preparing','Queued','Running','Waiting for Runtime','Awaiting Approval','Checking')",[id])?;
        }
        "resume" => {
            ensure!(
                change(&c, id, "Waiting for Runtime", "Checking")?,
                "Resume tidak tersedia"
            )
        }
        "approve" => {
            c.execute_batch("BEGIN IMMEDIATE")?;
            let r = run(&c, id)?;
            let w = one(&c, s(&r, "workflow"))?;
            ensure!(
                w["missing"] != true && w["policy"] != "Pending Setup",
                "Review the workflow first"
            );
            ensure!(
                change(&c, id, "Awaiting Approval", "Checking")?,
                "Persetujuan kedaluwarsa"
            );
            put(&c, &format!("approval{id}"), s(&r, "hash"))?;
            c.execute_batch("COMMIT")?;
        }
        "rollback" => {
            ensure!(
                change(&c, id, "Rollback Available", "Restoring")?,
                "Rollback tidak tersedia"
            )
        }
        "detect" => return host::detect(),
        "download" => return host::download(&a),
        "test" => {
            remote::test(&one(&c, s(&a, "key"))?)?;
        }
        _ => bail!("Operasi tidak tersedia"),
    }
    Ok(V::Null)
}
#[tauri::command]
async fn api(app: tauri::AppHandle, a: V) -> std::result::Result<V, String> {
    if s(&a, "op") == "testNotification" {
        return desktop::test(&app)
            .map(|_| V::Null)
            .map_err(|e| e.to_string());
    }
    let restart = matches!(s(&a, "op"), "update" | "migrate");
    let value =
        tauri::async_runtime::spawn_blocking(move || request(a).map_err(|e| format!("{e:#}")))
            .await
            .map_err(|e| e.to_string())??;
    if restart {
        std::process::exit(0)
    }
    Ok(value)
}
fn main() -> Result<()> {
    if let Ok(blob) = std::env::var("DEPLOY_RUNNER_ASKPASS") {
        return remote::askpass(&blob);
    }
    match std::env::args().nth(1).as_deref() {
        Some("--mcp") => return mcp::serve(),
        Some("--complete-update") => {
            let c = db()?;
            maintenance::integrity(&c)?;
            put(&c, "pause", "")?;
            return Ok(());
        }
        Some("--verify-update") => {
            let c = db()?;
            maintenance::integrity(&c)?;
            return Ok(());
        }
        Some("--build-only") => {
            let args: Vec<_> = std::env::args_os().skip(2).collect();
            ensure!(
                args.len() == 3,
                "--build-only <source> <workflow.yml> <new-output-directory>"
            );
            let out = PathBuf::from(&args[2]);
            fs::create_dir(&out)?;
            std::env::set_var("DEPLOY_RUNNER_DATA", &out);
            let result = runner::preview::build(
                Path::new(&args[0]),
                args[1].to_str().context("Nama workflow")?,
            );
            if let Err(ref e) = result {
                fs::write(out.join("error.txt"), format!("{e:#}"))?
            }
            return result;
        }
        Some("--service") => return host::service(),
        Some("--worker") => {
            init()?;
            return runner::worker();
        }
        Some("--smoke") => return runner::smoke(),
        _ => (),
    }
    init()?;
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            desktop::open(app)
        }))
        .setup(|app| {
            desktop::setup(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.hide().is_ok() {
                    api.prevent_close();
                }
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![api])
        .run(tauri::generate_context!())?;
    Ok(())
}
