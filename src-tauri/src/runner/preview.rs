use super::*;
// A fresh database keeps this process independent of the real service and its credentials.
pub fn build(folder: &Path, file: &str) -> Result<()> {
    init()?;
    let c = db()?;
    ensure!(!file.contains(['/', '\\']), "Nama workflow tidak valid");
    let pid = request(
        json!({"op":"save","item":{"name":"Local preview","kind":"project","path":folder,"source":"Local Folder"}}),
    )?;
    let key = format!("{}:{file}", pid.as_str().unwrap());
    let mut w = one(&c, &key)?;
    let spec = parse(s(&w, "raw"))?;
    ensure!(
        spec.deployment.strategy == "scripted",
        "Hanya workflow scripted yang dapat dipratinjau"
    );
    for (name, ver) in &spec.runtime {
        ensure!(
            name == "go",
            "CLI preview mendukung Go. Gunakan desktop untuk runtime lainnya"
        );
        let exe = output(cmd("where.exe").arg("go.exe"))?
            .lines()
            .next()
            .context("Go tidak ditemukan")?
            .to_string();
        let actual = output(cmd(&exe).arg("version").env("GOTOOLCHAIN", "local"))?;
        let found = actual
            .split_whitespace()
            .nth(2)
            .context("Versi Go")?
            .trim_start_matches("go");
        ensure!(version_ok(found, ver), "Butuh Go {ver}, ada {found}");
        request(
            json!({"op":"save","item":{"name":name,"kind":"runtime","version":found,"path":exe}}),
        )?;
    }
    w["policy"] = json!("Auto Trust");
    save(&c, &w)?;
    let id = queue(&c, &w, "Build only", None)?;
    ensure!(change(&c, id, "Pending", "Preparing")?, "Gagal memulai");
    task(id, "Preparing");
    if change(&c, id, "Queued", "Running")? {
        task(id, "Running")
    }
    let result = json!({"status":status(&c,id),"run":run(&c,id)?,"logs":request(json!({"op":"logs","id":id}))?});
    fs::write(
        root().join("report.json"),
        serde_json::to_vec_pretty(&result)?,
    )?;
    ensure!(status(&c, id) == "Success", "Lihat report.json");
    Ok(())
}
