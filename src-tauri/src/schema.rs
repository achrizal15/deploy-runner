use super::*;
use serde::Deserialize;
use std::collections::BTreeMap as Map;

#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Workflow {
    pub name: String,
    pub environment: String,
    pub on: Triggers,
    pub runtime: Map<String, String>,
    pub env: Map<String, String>,
    pub concurrency: Concurrency,
    pub deployment: Deployment,
    pub steps: Vec<Step>,
    pub jobs: Map<String, Job>,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Job {
    pub steps: Vec<Step>,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Triggers {
    pub manual: Option<bool>,
    pub git: Option<Git>,
    pub schedule: Vec<Schedule>,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Git {
    pub branches: Vec<String>,
    pub interval: String,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub cron: String,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Concurrency {
    pub group: String,
    pub strategy: String,
    pub max_parallel: Option<usize>,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Deployment {
    pub strategy: String,
    pub backup: Mode,
    pub rollback: Mode,
    pub shared: Vec<String>,
    pub keep_releases: Option<usize>,
    pub health_check: Option<Health>,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Mode {
    pub mode: String,
    pub on: Vec<String>,
    pub keep: Option<usize>,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Health {
    pub url: String,
    #[serde(rename = "expected-status")]
    pub status: Option<u16>,
    pub retries: Option<u32>,
    pub timeout: String,
    pub interval: String,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Step {
    pub name: String,
    pub run: String,
    pub runs_on: String,
    pub uses: String,
    pub with: Options,
    pub env: Map<String, String>,
}
#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Options {
    pub script: String,
    pub source: String,
    pub destination: String,
    pub mode: String,
    pub on_conflict: String,
    pub exclude: Vec<String>,
    pub url: String,
    pub expected_status: Option<u16>,
}
pub fn schedule(s: &str) -> Result<cron::Schedule> {
    ensure!(
        s.split_whitespace().count() == 5,
        "Cron memerlukan 5 kolom: {s}"
    );
    Ok(format!("0 {s}").parse()?)
}
pub fn secs(s: &str, d: u64) -> Result<u64> {
    if s.is_empty() {
        return Ok(d);
    }
    let n = s.strip_suffix('s').unwrap_or(s).parse::<u64>()?;
    ensure!((1..=86400).contains(&n), "Durasi harus 1–86400 detik");
    Ok(n)
}
pub fn parse(raw: &str) -> Result<Workflow> {
    let mut w: Workflow = serde_yaml::from_str(raw)?;
    ensure!(!w.name.trim().is_empty(), "name wajib diisi");
    ensure!(
        w.jobs.is_empty() != w.steps.is_empty(),
        "Gunakan steps atau jobs"
    );
    // Preserve YAML declaration order when flattening jobs.
    let doc: serde_yaml::Value = serde_yaml::from_str(raw)?;
    if let Some(jobs) = doc["jobs"].as_mapping() {
        for k in jobs.keys() {
            let name = k.as_str().context("Nama job harus teks")?;
            for mut s in w.jobs[name].steps.clone() {
                if s.name.is_empty() {
                    s.name = format!("{name} · {}", w.steps.len() + 1)
                }
                w.steps.push(s)
            }
        }
    }
    ensure!(!w.steps.is_empty(), "steps kosong");
    for x in &w.on.schedule {
        schedule(&x.cron)?;
    }
    if let Some(g) = &w.on.git {
        secs(&g.interval, 60)?;
    }
    let c = &w.concurrency;
    ensure!(
        matches!(
            c.strategy.as_str(),
            "" | "fifo" | "parallel" | "cancel-previous" | "latest-only"
        ) && c.max_parallel.unwrap_or(1) > 0,
        "concurrency.strategy atau max-parallel tidak valid"
    );
    let d = &w.deployment;
    ensure!(
        d.strategy != "atomic" || !w.environment.is_empty(),
        "Atomic memerlukan environment"
    );
    ensure!(
        d.rollback
            .on
            .iter()
            .all(|x| matches!(x.as_str(), "health-check-failure" | "post-deploy-failure")),
        "deployment.rollback.on tidak dikenal"
    );
    ensure!(
        d.strategy == "atomic" || d.shared.is_empty(),
        "shared hanya berlaku pada atomic"
    );
    ensure!(
        matches!(d.strategy.as_str(), "" | "atomic" | "direct" | "scripted"),
        "deployment.strategy tidak valid"
    );
    ensure!(
        matches!(
            d.backup.mode.as_str(),
            "" | "incremental" | "full" | "disabled"
        ),
        "backup.mode tidak valid"
    );
    ensure!(
        matches!(
            d.rollback.mode.as_str(),
            "" | "automatic" | "manual" | "disabled"
        ),
        "rollback.mode tidak valid"
    );
    ensure!(
        d.strategy == "atomic"
            || d.backup.mode != "disabled"
            || matches!(d.rollback.mode.as_str(), "" | "disabled"),
        "deployment.backup.mode: aktifkan backup untuk rollback direct"
    );
    ensure!(
        d.keep_releases.unwrap_or(5) >= 2 && d.backup.keep.unwrap_or(5) > 0,
        "Simpan minimal 2 release dan 1 backup"
    );
    if let Some(h) = &d.health_check {
        secs(&h.interval, 5)?;
        secs(&h.timeout, 10)?;
        ensure!(!h.url.is_empty(), "health-check.url kosong");
    }
    if d.strategy == "scripted" {
        ensure!(!w.environment.is_empty()&&d.health_check.is_none()&&d.rollback.mode.is_empty()&&d.backup.mode.is_empty(),"scripted memerlukan environment dan menangani backup, health check dan rollback sendiri");
        let n = w.steps.len();
        ensure!(
            n >= 2 && w.steps[n - 2].uses == "archive" && w.steps[n - 1].uses == "publish",
            "Dua langkah terakhir harus archive lalu publish"
        );
        ensure!(
            w.steps[..n - 2]
                .iter()
                .all(|s| s.uses.is_empty() && s.runs_on != "remote"),
            "Sebelum archive hanya boleh ada run lokal"
        );
        release::relative(&w.steps[n - 2].with.source)?;
        let opts = &w.steps[n - 1].with;
        release::relative(&opts.script)?;
        remote::path(&opts.destination)?;
    }
    for (i, s) in w.steps.iter().enumerate() {
        ensure!(
            s.uses != "http" || !s.with.url.is_empty(),
            "steps[{i}].with.url kosong"
        );
        ensure!(
            s.uses.is_empty() || s.runs_on != "remote",
            "steps[{i}]: runs-on remote hanya untuk run"
        );
        runner::masks(&s.with.exclude)?;
        ensure!(
            s.run.is_empty() != s.uses.is_empty(),
            "steps[{}]: pilih run atau uses",
            i
        );
        ensure!(
            matches!(s.runs_on.as_str(), "" | "local" | "remote"),
            "steps[{i}].runs-on tidak valid"
        );
        ensure!(
            matches!(s.uses.as_str(), "" | "upload" | "sync" | "http")
                || (d.strategy == "scripted" && matches!(s.uses.as_str(), "archive" | "publish")),
            "steps[{i}].uses tidak didukung"
        );
        if s.runs_on == "remote" || matches!(s.uses.as_str(), "sync" | "upload") {
            ensure!(
                !w.environment.is_empty(),
                "steps[{i}] memerlukan environment"
            )
        }
        ensure!(
            matches!(s.with.mode.as_str(), "" | "tracked" | "update" | "mirror")
                && matches!(
                    s.with.on_conflict.as_str(),
                    "" | "fail" | "skip" | "backup" | "overwrite"
                ),
            "steps[{i}].with: mode konflik atau sync salah"
        );
    }
    Ok(w)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_combinations() {
        for x in [
            "  backup: {mode: disabled}\n  rollback: {mode: manual}",
            "  backup: {mode: disabled}\n  rollback: {mode: automatic}",
            "  unknown: key",
        ] {
            assert!(parse(&format!(
                "name: X\nsteps: [{{run: echo}}]\ndeployment:\n{x}"
            ))
            .is_err())
        }
    }
    #[test]
    fn order() {
        let w=parse("name: Example\non:\n  schedule: [{cron: '0 2 * * *'}]\njobs:\n  z:\n    steps: [{run: first}]\n  a:\n    steps: [{run: second}]").unwrap();
        assert_eq!(w.steps[0].run, "first");
    }
}
