//! asyris-agentpc — the "agent computer" control service.
//!
//! One shared Linux machine, many ghosts. Every ghost gets its own X display
//! (Xvfb :N), its own XFCE session, its own Linux user + home (when running as
//! root), and two loopback-only VNC servers (view-only + control) that are
//! exposed to clients only through the token-protected websocket proxy here.

mod api;
mod desktop;
mod screen;
mod sys;
mod vnc;

use std::{collections::HashMap, net::SocketAddr, path::PathBuf, sync::Arc, time::Instant};
use tokio::sync::{Mutex, RwLock};

#[derive(Clone, Debug)]
pub struct Config {
    pub bind: SocketAddr,
    pub token: String,
    /// Directory with session.sh / bin helpers.
    pub scripts_dir: PathBuf,
    /// Writable state dir (homes when not isolating users, logs).
    pub data_dir: PathBuf,
    pub novnc_dir: PathBuf,
    pub web_dir: PathBuf,
    pub display_base: u32,
    pub vnc_port_base: u16,
    pub max_desktops: usize,
    /// true: each agent is a separate Linux user (requires root).
    pub isolate_users: bool,
    pub default_width: u32,
    pub default_height: u32,
}

impl Config {
    fn from_env() -> anyhow::Result<Self> {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
        let token = std::env::var("AGENTPC_TOKEN")
            .map_err(|_| anyhow::anyhow!("AGENTPC_TOKEN must be set (min 16 chars)"))?;
        anyhow::ensure!(token.len() >= 16, "AGENTPC_TOKEN must be at least 16 characters");
        let is_root = unsafe { libc::geteuid() } == 0;
        let isolate = match env("AGENTPC_ISOLATION", "auto").as_str() {
            "users" => true,
            "none" => false,
            _ => is_root,
        };
        anyhow::ensure!(!isolate || is_root, "AGENTPC_ISOLATION=users requires running as root");
        Ok(Self {
            bind: env("AGENTPC_BIND", "127.0.0.1:8797").parse()?,
            token,
            scripts_dir: env("AGENTPC_SCRIPTS", "/opt/agentpc/scripts").into(),
            data_dir: env("AGENTPC_DATA", "/var/lib/agentpc").into(),
            novnc_dir: env("AGENTPC_NOVNC", "/usr/share/novnc").into(),
            web_dir: env("AGENTPC_WEB", "/opt/agentpc/web").into(),
            display_base: env("AGENTPC_DISPLAY_BASE", "20").parse()?,
            vnc_port_base: env("AGENTPC_VNC_PORT_BASE", "16000").parse()?,
            max_desktops: env("AGENTPC_MAX_DESKTOPS", "8").parse()?,
            isolate_users: isolate,
            default_width: env("AGENTPC_WIDTH", "1920").parse()?,
            default_height: env("AGENTPC_HEIGHT", "1200").parse()?,
        })
    }
}

pub struct Ticket {
    pub agent: String,
    pub expires: Instant,
}

pub struct AppState {
    pub cfg: Config,
    pub desktops: RwLock<HashMap<String, Arc<desktop::Desktop>>>,
    /// Serialises create/delete so display numbers are never handed out twice.
    pub lifecycle: Mutex<()>,
    pub tickets: Mutex<HashMap<String, Ticket>>,
}

pub type Shared = Arc<AppState>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();
    let cfg = Config::from_env()?;
    std::fs::create_dir_all(&cfg.data_dir)?;
    tracing::info!(bind = %cfg.bind, isolate_users = cfg.isolate_users, "asyris-agentpc starting");

    let state: Shared = Arc::new(AppState {
        cfg: cfg.clone(),
        desktops: RwLock::new(HashMap::new()),
        lifecycle: Mutex::new(()),
        tickets: Mutex::new(HashMap::new()),
    });

    let app = api::router(state.clone());
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    let st = state.clone();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
            tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
            tracing::info!("shutting down, stopping all desktops");
            let all: Vec<_> = st.desktops.write().await.drain().map(|(_, d)| d).collect();
            for d in all {
                d.stop(false).await;
            }
        })
        .await?;
    Ok(())
}
