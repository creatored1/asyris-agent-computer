//! One agent desktop: Xvfb display + XFCE session + 2 loopback VNC servers.

use crate::Config;
use serde::Serialize;
use std::{
    os::unix::process::CommandExt as _,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{process::Command, sync::{watch, Mutex}};

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Holder {
    Agent,
    User,
}

pub struct Desktop {
    pub id: String,
    pub display: u32,
    pub width: u32,
    pub height: u32,
    pub user: String,
    pub uid: u32,
    pub gid: u32,
    pub home: PathBuf,
    pub xauth: PathBuf,
    pub cookie: Vec<u8>,
    pub vnc_view_port: u16,
    pub vnc_ctl_port: u16,
    /// Random per-server VNC passwords. Loopback ports are reachable by every
    /// local user, so without these one ghost could drive another's screen.
    /// Only this service knows them; it does the VNC auth itself in the proxy.
    pub vnc_pw_view: String,
    pub vnc_pw_ctl: String,
    pub created_unix: u64,
    pub scripts_dir: PathBuf,
    /// Process-group ids we own (Xvfb, session, VNC, background execs).
    pub pgids: Mutex<Vec<i32>>,
    /// Who drives the mouse/keyboard. When `User`, agent input is refused (423).
    pub holder_tx: watch::Sender<Holder>,
    pub last_action_unix: AtomicU64,
    pub last_action: std::sync::Mutex<String>,
    pub isolated: bool,
    stopped: AtomicBool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Agent users live in 61000..65000; `pkill -u` is only ever used inside it.
const AGENT_UID_MIN: u32 = 61000;

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 24
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
}

fn display_free(n: u32) -> bool {
    !Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() && !Path::new(&format!("/tmp/.X{n}-lock")).exists()
}

async fn run_ok(cmd: &mut Command) -> anyhow::Result<String> {
    let out = cmd.output().await?;
    anyhow::ensure!(
        out.status.success(),
        "{:?} failed: {}",
        cmd.as_std().get_program(),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn lookup_ids(user: &str) -> anyhow::Result<(u32, u32)> {
    let passwd = std::fs::read_to_string("/etc/passwd")?;
    for line in passwd.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() > 3 && f[0] == user {
            return Ok((f[2].parse()?, f[3].parse()?));
        }
    }
    anyhow::bail!("user {user} not found")
}

pub struct CreateOpts {
    pub width: u32,
    pub height: u32,
}

impl Desktop {
    pub async fn create(cfg: &Config, id: &str, used: &[u32], o: CreateOpts) -> anyhow::Result<Desktop> {
        let display = (cfg.display_base..cfg.display_base + 200)
            .find(|n| !used.contains(n) && display_free(*n))
            .ok_or_else(|| anyhow::anyhow!("no free X display"))?;

        // --- identity + home ---
        let (user, uid, gid, home) = if cfg.isolate_users {
            let user = format!("agent-{id}");
            if lookup_ids(&user).is_err() {
                // Dedicated uid range, so agent uids never alias a real user on the host.
                run_ok(Command::new("useradd").args([
                    "-m", "-s", "/bin/bash", "-c", "Asyris ghost",
                    "-K", "UID_MIN=61000", "-K", "UID_MAX=64999", "-K", "GID_MIN=61000", "-K", "GID_MAX=64999",
                    &user,
                ])).await?;
            }
            let (uid, gid) = lookup_ids(&user)?;
            anyhow::ensure!(uid >= AGENT_UID_MIN, "{user} has uid {uid} outside the agent range; refusing to use it");
            (user.clone(), uid, gid, PathBuf::from(format!("/home/{user}")))
        } else {
            let uid = unsafe { libc::geteuid() };
            let gid = unsafe { libc::getegid() };
            let home = cfg.data_dir.join("homes").join(id);
            std::fs::create_dir_all(&home)?;
            (std::env::var("USER").unwrap_or_else(|_| "agent".into()), uid, gid, home)
        };
        std::fs::create_dir_all(home.join(".agentpc"))?;

        // --- X auth cookie: only this agent (and the service) can talk to :N ---
        let cookie: [u8; 16] = rand::random();
        let xauth = home.join(".Xauthority");
        let _ = std::fs::remove_file(&xauth);
        run_ok(Command::new("xauth").arg("-f").arg(&xauth).args([
            "add",
            &format!(":{display}"),
            "MIT-MAGIC-COOKIE-1",
            &hex::encode(cookie),
        ]))
        .await?;
        if cfg.isolate_users {
            run_ok(Command::new("chown").args(["-R", &format!("{uid}:{gid}")]).arg(&home)).await?;
            run_ok(Command::new("chmod").args(["700"]).arg(&home)).await?;
        }

        let vnc_view_port = cfg.vnc_port_base + (display as u16) * 2;
        let (holder_tx, _) = watch::channel(Holder::Agent);
        let d = Desktop {
            id: id.to_string(),
            display,
            width: o.width,
            height: o.height,
            user,
            uid,
            gid,
            home,
            xauth,
            cookie: cookie.to_vec(),
            vnc_view_port,
            vnc_ctl_port: vnc_view_port + 1,
            vnc_pw_view: random_pw(),
            vnc_pw_ctl: random_pw(),
            created_unix: now(),
            scripts_dir: cfg.scripts_dir.clone(),
            pgids: Mutex::new(vec![]),
            holder_tx,
            last_action_unix: AtomicU64::new(now()),
            last_action: std::sync::Mutex::new("created".into()),
            isolated: cfg.isolate_users,
            stopped: AtomicBool::new(false),
        };

        let log = |name: &str| d.home.join(".agentpc").join(format!("{name}.log"));
        // Xvfb
        d.spawn_bg(
            "Xvfb",
            &[
                &format!(":{display}"),
                "-screen", "0", &format!("{}x{}x24", o.width, o.height),
                "-auth", d.xauth.to_str().unwrap(),
                "-nolisten", "tcp", "-noreset",
                "+extension", "GLX", "+extension", "RANDR", "+render", "-dpi", "96",
            ],
            &log("xvfb"),
        )
        .await?;
        let sock = PathBuf::from(format!("/tmp/.X11-unix/X{display}"));
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if !sock.exists() {
            d.stop(false).await;
            anyhow::bail!("Xvfb :{display} did not start (see {})", log("xvfb").display());
        }
        // Desktop session (XFCE) as the agent user.
        let session = d.scripts_dir.join("session.sh");
        d.spawn_bg("bash", &[session.to_str().unwrap()], &log("session")).await?;
        // Two VNC servers, loopback only, reachable solely through our ws proxy.
        for (port, view_only) in [(d.vnc_view_port, true), (d.vnc_ctl_port, false)] {
            let p = port.to_string();
            let disp = format!(":{display}");
            // Password file: 0600, owned by the agent, deleted by x11vnc after reading (rm:).
            let pwf = d.home.join(".agentpc").join(if view_only { "vnc-view.pw" } else { "vnc-ctl.pw" });
            {
                use std::os::unix::fs::OpenOptionsExt;
                use std::io::Write;
                let mut f = std::fs::OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&pwf)?;
                writeln!(f, "{}", if view_only { &d.vnc_pw_view } else { &d.vnc_pw_ctl })?;
            }
            if d.isolated {
                let _ = std::os::unix::fs::chown(&pwf, Some(d.uid), Some(d.gid));
            }
            let pwarg = format!("rm:{}", pwf.display());
            let mut args = vec![
                "-display", &disp, "-auth", d.xauth.to_str().unwrap(),
                "-localhost", "-rfbport", &p, "-passwdfile", &pwarg, "-shared", "-forever",
                "-noxdamage", "-norc", "-quiet", "-skip_lockkeys", "-nodpms", "-cursor", "arrow",
            ];
            if view_only {
                args.push("-viewonly");
            }
            d.spawn_bg("x11vnc", &args, &log(if view_only { "vnc-view" } else { "vnc-ctl" })).await?;
        }
        Ok(d)
    }

    pub fn holder(&self) -> Holder {
        *self.holder_tx.borrow()
    }

    pub fn env(&self) -> Vec<(String, String)> {
        let bin = self.scripts_dir.join("bin");
        vec![
            ("DISPLAY".into(), format!(":{}", self.display)),
            ("XAUTHORITY".into(), self.xauth.display().to_string()),
            ("HOME".into(), self.home.display().to_string()),
            ("USER".into(), self.user.clone()),
            ("LOGNAME".into(), self.user.clone()),
            ("SHELL".into(), "/bin/bash".into()),
            ("LANG".into(), "ru_RU.UTF-8".into()),
            ("LC_ALL".into(), "C.UTF-8".into()),
            ("PATH".into(), format!("{}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", bin.display())),
            ("AGENTPC_ID".into(), self.id.clone()),
            ("AGENTPC_SCRIPTS".into(), self.scripts_dir.display().to_string()),
            ("XDG_RUNTIME_DIR".into(), self.home.join(".agentpc/run").display().to_string()),
        ]
        .into_iter()
        .chain(
            // A few host settings that agents should inherit.
            ["TZ", "AGENTPC_CHROME_NO_SANDBOX", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy"]
                .iter()
                .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v))),
        )
        .collect()
    }

    /// Build a command that runs as the agent (own uid in isolated mode), in its
    /// own process group, with a clean env pointed at its display.
    pub fn command(&self, prog: &str, args: &[&str]) -> Command {
        let mut std_cmd = std::process::Command::new(prog);
        std_cmd.args(args).env_clear().envs(self.env()).current_dir(&self.home).process_group(0);
        if self.isolated {
            std_cmd.uid(self.uid).gid(self.gid);
        }
        let _ = std::fs::create_dir_all(self.home.join(".agentpc/run"));
        if self.isolated {
            let _ = std::os::unix::fs::chown(self.home.join(".agentpc/run"), Some(self.uid), Some(self.gid));
        }
        let mut cmd = Command::from(std_cmd);
        cmd.kill_on_drop(false);
        cmd
    }

    async fn spawn_bg(&self, prog: &str, args: &[&str], log: &Path) -> anyhow::Result<i32> {
        let f = std::fs::OpenOptions::new().create(true).append(true).open(log)?;
        if self.isolated {
            let _ = std::os::unix::fs::chown(log, Some(self.uid), Some(self.gid));
        }
        let child = self
            .command(prog, args)
            .stdin(Stdio::null())
            .stdout(f.try_clone()?)
            .stderr(f)
            .spawn()
            .map_err(|e| anyhow::anyhow!("spawn {prog}: {e}"))?;
        let pid = child.id().unwrap_or(0) as i32;
        self.pgids.lock().await.push(pid);
        // Reap in background so we never leave zombies.
        tokio::spawn(async move {
            let mut child = child;
            let _ = child.wait().await;
        });
        Ok(pid)
    }

    pub fn touch(&self, what: impl Into<String>) {
        self.last_action_unix.store(now(), Ordering::Relaxed);
        *self.last_action.lock().unwrap() = what.into();
    }

    /// Run xdotool against this display (as the agent).
    pub async fn xdotool(&self, args: &[String]) -> anyhow::Result<String> {
        let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let out = tokio::time::timeout(
            Duration::from_secs(20),
            self.command("xdotool", &a).stdin(Stdio::null()).output(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("xdotool timed out"))??;
        anyhow::ensure!(out.status.success(), "xdotool: {}", String::from_utf8_lossy(&out.stderr).trim());
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Put text on the clipboard (xclip stays alive serving it) — used for paste-typing.
    pub async fn set_clipboard(&self, text: &str) -> anyhow::Result<()> {
        use tokio::io::AsyncWriteExt;
        let mut child = self
            .command("xclip", &["-selection", "clipboard", "-quiet"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(text.as_bytes()).await?;
        drop(stdin);
        let pid = child.id().unwrap_or(0) as i32;
        self.pgids.lock().await.push(pid);
        tokio::spawn(async move { let _ = child.wait().await; });
        tokio::time::sleep(Duration::from_millis(120)).await;
        Ok(())
    }

    pub async fn exec(&self, cmd: &str, timeout: Duration, background: bool) -> anyhow::Result<ExecResult> {
        // Login shells reset PATH via /etc/profile, so re-add our helper bin.
        let full = format!("export PATH={}:$PATH; {cmd}", self.scripts_dir.join("bin").display());
        let cmd = full.as_str();
        if background {
            let log = self.home.join(".agentpc").join(format!("exec-{}.log", now()));
            let pid = self.spawn_bg("bash", &["-lc", cmd], &log).await?;
            return Ok(ExecResult { exit_code: None, stdout: String::new(), stderr: String::new(), timed_out: false, background_pid: Some(pid), log: Some(log.display().to_string()) });
        }
        let child = self
            .command("bash", &["-lc", cmd])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let pgid = child.id().unwrap_or(0) as i32;
        match tokio::time::timeout(timeout, child.wait_with_output()).await {
            Ok(out) => {
                let out = out?;
                Ok(ExecResult {
                    exit_code: out.status.code(),
                    stdout: cap(&out.stdout),
                    stderr: cap(&out.stderr),
                    timed_out: false,
                    background_pid: None,
                    log: None,
                })
            }
            Err(_) => {
                if pgid > 0 {
                    unsafe { libc::kill(-pgid, libc::SIGKILL) };
                }
                Ok(ExecResult { exit_code: None, stdout: String::new(), stderr: format!("killed after {}s timeout", timeout.as_secs()), timed_out: true, background_pid: None, log: None })
            }
        }
    }

    /// Stop every process belonging to this desktop. `purge` also removes the
    /// Linux user and home (isolated mode) or the home dir (shared mode).
    pub async fn stop(&self, purge: bool) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        let pgids = self.pgids.lock().await.clone();
        for sig in [libc::SIGTERM, libc::SIGKILL] {
            for p in &pgids {
                if *p > 0 {
                    unsafe { libc::kill(-*p, sig) };
                }
            }
            if self.isolated && self.uid >= AGENT_UID_MIN {
                let s = if sig == libc::SIGTERM { "-TERM" } else { "-KILL" };
                let _ = Command::new("pkill").args([s, "-u", &self.user]).status().await;
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let _ = std::fs::remove_file(format!("/tmp/.X11-unix/X{}", self.display));
        let _ = std::fs::remove_file(format!("/tmp/.X{}-lock", self.display));
        if purge {
            if self.isolated {
                let _ = Command::new("userdel").args(["-r", &self.user]).status().await;
            } else {
                let _ = std::fs::remove_dir_all(&self.home);
            }
        }
    }
}

fn random_pw() -> String {
    use rand::Rng;
    const CS: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::thread_rng();
    (0..8).map(|_| CS[r.gen_range(0..CS.len())] as char).collect()
}

fn cap(b: &[u8]) -> String {
    const MAX: usize = 64 * 1024;
    let s = String::from_utf8_lossy(b);
    if s.len() > MAX {
        let mut end = MAX;
        while !s.is_char_boundary(end) { end -= 1; }
        format!("{}\n…[truncated {} bytes]", &s[..end], s.len() - end)
    } else {
        s.into_owned()
    }
}

#[derive(Serialize)]
pub struct ExecResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_pid: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}
