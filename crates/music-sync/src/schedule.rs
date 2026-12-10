//! Schedule and job commands of the CLI.

use music_sync_app::{App, model::JobKind, ports::Result};

use crate::{cli::ScheduleArgs, config::Config, display};

/// Shows or changes the web service's schedule. Without options it syncs in a loop, for a
/// systemd service, and never returns.
pub fn run(app: &App, config: &Config, args: &ScheduleArgs) -> Result<bool> {
    let change = args.on || args.off || args.every.is_some() || args.cron.is_some();
    if !args.show && !change {
        loop {
            if let Err(error) = app.sync(None) {
                eprintln!("Scheduled synchronization: {error}");
            }
            std::thread::sleep(config.interval);
        }
    }
    let mut schedule = app.schedule(config.interval.as_secs())?;
    if change {
        let cron = match (&args.cron, args.every) {
            (Some(cron), _) => Some(cron.as_str()),
            (None, Some(_)) => None,
            (None, None) => schedule.cron.as_deref(),
        };
        schedule = app.set_schedule(
            args.on || (!args.off && schedule.enabled),
            args.every.unwrap_or(schedule.interval_seconds),
            cron,
        )?;
    }
    let times = schedule.cron.as_deref().map_or_else(
        || format!("every {}", duration(schedule.interval_seconds)),
        |cron| format!("at \"{}\"", display(cron)),
    );
    println!(
        "Web schedule {}, {times}{}",
        if schedule.enabled { "on" } else { "off" },
        schedule
            .next_run_at
            .filter(|_| schedule.enabled)
            .map(|at| format!(". Next run at {at}."))
            .unwrap_or_default()
    );
    Ok(true)
}

/// Lists the latest jobs, or clears the finished ones.
pub fn jobs(app: &App, clear: bool, limit: usize) -> Result<bool> {
    if clear {
        app.clear_jobs()?;
        println!("Finished jobs cleared.");
        return Ok(true);
    }
    let state = app.snapshot()?;
    for job in state.jobs.iter().rev().take(limit) {
        let scope = match (job.kind, job.source_id) {
            (JobKind::Import, _) => "import".to_owned(),
            (JobKind::Library, _) => "library move".to_owned(),
            (JobKind::Sync, Some(id)) => format!("source #{id}"),
            (JobKind::Sync, None) => "all sources".to_owned(),
        };
        println!(
            "#{} {} {} {} – {}",
            job.id,
            job.completed_at.as_deref().unwrap_or(&job.started_at),
            job.status,
            scope,
            display(&job.message)
        );
    }
    Ok(true)
}

fn duration(seconds: u64) -> String {
    match seconds {
        s if s % 86400 == 0 => plural(s / 86400, "day"),
        s if s % 3600 == 0 => plural(s / 3600, "hour"),
        s if s % 60 == 0 => plural(s / 60, "minute"),
        s => format!("{s} seconds"),
    }
}

fn plural(count: u64, unit: &str) -> String {
    if count == 1 {
        format!("1 {unit}")
    } else {
        format!("{count} {unit}s")
    }
}
