//! Machine metrics from /proc (no extra deps).
use serde::Serialize;
use std::time::Duration;

#[derive(Serialize)]
pub struct Machine {
    pub cpu_percent: f32,
    pub cpus: usize,
    pub load_avg: [f32; 3],
    pub mem_total_mb: u64,
    pub mem_available_mb: u64,
    pub disk_total_gb: f32,
    pub disk_free_gb: f32,
}

fn cpu_times() -> Option<(u64, u64)> {
    let s = std::fs::read_to_string("/proc/stat").ok()?;
    let line = s.lines().next()?;
    let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    let idle = v.get(3)? + v.get(4).unwrap_or(&0);
    Some((v.iter().sum(), idle))
}

pub async fn machine(path: &std::path::Path) -> Machine {
    let a = cpu_times();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let b = cpu_times();
    let cpu_percent = match (a, b) {
        (Some((t1, i1)), Some((t2, i2))) if t2 > t1 => 100.0 * (1.0 - (i2 - i1) as f32 / (t2 - t1) as f32),
        _ => 0.0,
    };
    let mut total = 0;
    let mut avail = 0;
    if let Ok(m) = std::fs::read_to_string("/proc/meminfo") {
        for l in m.lines() {
            let kb = || l.split_whitespace().nth(1).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
            if l.starts_with("MemTotal:") { total = kb() / 1024; }
            if l.starts_with("MemAvailable:") { avail = kb() / 1024; }
        }
    }
    let la: Vec<f32> = std::fs::read_to_string("/proc/loadavg").unwrap_or_default().split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect();
    let (dt, df) = unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        if libc::statvfs(c.as_ptr(), &mut st) == 0 {
            let f = st.f_frsize as f64;
            ((st.f_blocks as f64 * f / 1e9) as f32, (st.f_bavail as f64 * f / 1e9) as f32)
        } else { (0.0, 0.0) }
    };
    Machine {
        cpu_percent,
        cpus: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        load_avg: [la.first().copied().unwrap_or(0.0), la.get(1).copied().unwrap_or(0.0), la.get(2).copied().unwrap_or(0.0)],
        mem_total_mb: total,
        mem_available_mb: avail,
        disk_total_gb: dt,
        disk_free_gb: df,
    }
}

/// Proportional memory (PSS, MB) of all processes whose process group is in `pgids`
/// or (isolated mode) whose real uid is `uid`.
pub fn rss_mb(pgids: &[i32], uid: Option<u32>) -> (u64, usize) {
    let mut kb = 0u64;
    let mut n = 0usize;
    let Ok(rd) = std::fs::read_dir("/proc") else { return (0, 0) };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else { continue };
        let mut puid = None;
        let mut rss = 0;
        for l in status.lines() {
            if l.starts_with("Uid:") { puid = l.split_whitespace().nth(1).and_then(|x| x.parse::<u32>().ok()); }
            if l.starts_with("VmRSS:") { rss = l.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0); }
        }
        let pgrp = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|s| {
            let after = s.rsplit_once(')')?.1.to_string();
            after.split_whitespace().nth(2)?.parse::<i32>().ok()
        });
        let hit = match uid { Some(u) => puid == Some(u), None => pgrp.is_some_and(|g| pgids.contains(&g)) };
        if hit {
            // Prefer PSS (shared pages split fairly) over RSS.
            let pss = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok().and_then(|r| {
                r.lines().find(|l| l.starts_with("Pss:"))?.split_whitespace().nth(1)?.parse::<u64>().ok()
            });
            kb += pss.unwrap_or(rss); n += 1;
        }
    }
    (kb / 1024, n)
}
