use super::*;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager,
};
use windows::{
    core::{IInspectable, HSTRING},
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
};

const APP_ID: &str = "local.deploy.runner";

pub fn open(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn register() -> Result<()> {
    let key = format!(r"HKCU\Software\Classes\AppUserModelId\{APP_ID}");
    let reg = PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot")?)
        .join("System32/reg.exe");
    output(cmd(reg.to_str().context("reg")?).args([
        "add",
        &key,
        "/v",
        "DisplayName",
        "/t",
        "REG_SZ",
        "/d",
        "Deploy Runner",
        "/f",
    ]))?;
    Ok(())
}

fn toast(app: &tauri::AppHandle, id: i64, title: &str, body: &str) -> Result<()> {
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?;
    // A fresh app ID may have no notification settings until its first Show.
    if let Ok(setting) = notifier.Setting() {
        ensure!(
            setting == NotificationSetting::Enabled,
            "Enable Deploy Runner in Windows Settings > System > Notifications."
        );
    }
    let xml = XmlDocument::new()?;
    let approval = title == "Approval required";
    let duration = if approval { " duration='long'" } else { "" };
    xml.LoadXml(&HSTRING::from(format!("<toast{duration}><visual><binding template=\"ToastGeneric\"><text/><text/></binding></visual></toast>")))?;
    let nodes = xml.GetElementsByTagName(&HSTRING::from("text"))?;
    for (i, value) in [title, body].iter().enumerate() {
        nodes.Item(i as u32)?.SetInnerText(&HSTRING::from(*value))?;
    }
    let message = ToastNotification::CreateToastNotification(&xml)?;
    // A completion must not replace the earlier approval in Notification Center.
    message.SetGroup(&HSTRING::from(if approval { "approval" } else { "result" }))?;
    message.SetTag(&HSTRING::from(id.to_string()))?;
    let handle = app.clone();
    message.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, _| {
            open(&handle);
            if id > 0 {
                let _ = handle.emit("open-run", id);
            }
            Ok(())
        },
    ))?;
    notifier.Show(&message)?;
    Ok(())
}

pub fn test(app: &tauri::AppHandle) -> Result<()> {
    register()?;
    toast(
        app,
        0,
        "Deploy Runner",
        "Test notification · Approval requests and deployment results will appear here.",
    )
}

fn prepare(c: &Connection) -> Result<()> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS desktop_alerts(run INTEGER PRIMARY KEY,status TEXT,sent INTEGER DEFAULT 0);
    CREATE TRIGGER IF NOT EXISTS deployment_alert AFTER UPDATE OF status ON runs
    WHEN OLD.status <> NEW.status BEGIN
      DELETE FROM desktop_alerts WHERE run=NEW.id;
      INSERT INTO desktop_alerts(run,status) SELECT NEW.id,NEW.status WHERE NEW.status IN
      ('Awaiting Approval','Success','Failed','Interrupted','Rolled Back','Rollback Available','Cancelled');
    END;
    INSERT OR IGNORE INTO desktop_alerts(run,status) SELECT id,status FROM runs WHERE status='Awaiting Approval';")?;
    Ok(())
}

fn deliver(c: &Connection, mut send: impl FnMut(i64, &str, &str) -> Result<()>) -> Result<()> {
    let mut q=c.prepare("SELECT r.id,r.status,json_extract(r.v,'$.project'),json_extract(r.v,'$.name') FROM desktop_alerts a JOIN runs r ON a.run=r.id AND a.status=r.status WHERE a.sent=0 ORDER BY r.id")?;
    let alerts = q
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    let mut failed = false;
    for (id, status, project, name) in alerts {
        let title = match status.as_str() {
            "Awaiting Approval" => "Approval required",
            "Success" => "Deployment successful",
            "Rollback Available" => "Deployment failed · Rollback available",
            "Rolled Back" => "Deployment rolled back",
            "Interrupted" => "Deployment interrupted",
            "Cancelled" => "Deployment cancelled",
            _ => "Deployment failed",
        };
        if let Err(error) = send(id, title, &format!("{project} · #{id} · {name}")) {
            failed = true;
            let reason = format!("{status}: {error}");
            let key = format!("notification-error:{id}");
            if get(c, &key) != reason {
                log(c, id, "Notification", &reason);
                put(c, &key, &reason)?;
            }
            continue;
        }
        log(c, id, "Notification", &format!("Sent to Windows: {status}"));
        c.execute(
            "UPDATE desktop_alerts SET sent=1 WHERE run=? AND status=?",
            params![id, status],
        )?;
    }
    ensure!(!failed, "Windows notification pending retry");
    Ok(())
}

pub fn setup(app: &mut tauri::App) -> Result<()> {
    let show = MenuItem::with_id(app, "open", "Open Deploy Runner", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "exit", "Quit Deploy Runner", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &exit])?;
    TrayIconBuilder::new()
        .icon(app.default_window_icon().context("Missing icon")?.clone())
        .tooltip("Deploy Runner")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => open(app),
            "exit" => app.exit(0),
            _ => (),
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open(tray.app_handle())
            }
        })
        .build(app)?;
    let handle = app.handle().clone();
    prepare(&db()?)?;
    thread::spawn(move || {
        let _ = register();
        loop {
            let result = db().and_then(|c| deliver(&c, |id, t, b| toast(&handle, id, t, b)));
            thread::sleep(Duration::from_secs(if result.is_ok() { 2 } else { 30 }));
        }
    });
    if !root().join("installed").exists() {
        thread::spawn(|| {
            while let Err(e) = runner::worker() {
                let _ = fs::write(root().join("worker-error.log"), e.to_string());
                thread::sleep(Duration::from_secs(5));
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alerts_follow_approval_and_result_once() -> Result<()> {
        let c = Connection::open_in_memory()?;
        c.execute_batch(r#"CREATE TABLE runs(id INTEGER PRIMARY KEY,status TEXT,v TEXT);
        CREATE TABLE logs(run INTEGER,step TEXT,line TEXT,t INTEGER);
        CREATE TABLE kv(k TEXT PRIMARY KEY,v TEXT);
        INSERT INTO runs VALUES(1,'Success','{}'),(2,'Pending','{"project":"A&B","name":"Build"}');"#)?;
        prepare(&c)?;
        let mut events = vec![];
        for status in ["Awaiting Approval", "Running", "Success", "Failed"] {
            c.execute("UPDATE runs SET status=? WHERE id=2", [status])?;
            for _ in 0..2 {
                deliver(&c, |id, t, b| {
                    assert_eq!(id, 2);
                    assert!(b.contains("A&B"));
                    events.push(t.to_string());
                    Ok(())
                })?;
            }
        }
        let count: i64 = c.query_row(
            "SELECT count(*) FROM logs WHERE step='Notification'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(count, 3);
        assert_eq!(
            events,
            [
                "Approval required",
                "Deployment successful",
                "Deployment failed"
            ]
        );
        Ok(())
    }
}
