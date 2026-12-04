//! WebSocket <-> loopback VNC bridge (what websockify does, but behind our
//! token/ticket auth and aware of who holds control).
//!
//! The proxy terminates RFB security on both sides: it logs into x11vnc with
//! the desktop's secret VNC password, then offers the browser "None" auth
//! (the browser was already authorised by its ticket). So the VNC password
//! never leaves the service and other local users can't use the VNC ports.

use crate::desktop::{Desktop, Holder};
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpStream};

pub async fn bridge(ws: WebSocket, d: Arc<Desktop>, control: bool) {
    let port = if control { d.vnc_ctl_port } else { d.vnc_view_port };
    let tcp = match TcpStream::connect(("127.0.0.1", port)).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(agent = %d.id, port, "vnc connect failed: {e}");
            return;
        }
    };
    let _ = tcp.set_nodelay(true);
    let mut tcp = tcp;
    let pw = if control { &d.vnc_pw_ctl } else { &d.vnc_pw_view };
    if let Err(e) = vnc_login(&mut tcp, pw).await {
        tracing::warn!(agent = %d.id, "vnc login failed: {e:#}");
        return;
    }
    let (mut tr, mut tw) = tcp.into_split();
    let (mut wtx, mut wrx) = ws.split();
    // Browser-facing RFB 3.8 handshake with security type 1 (None).
    let mut pending: Vec<u8> = Vec::new();
    let hs = async {
        wtx.send(Message::Binary(b"RFB 003.008\n".to_vec().into())).await.ok()?;
        let v = ws_read(&mut wrx, &mut pending, 12).await?;
        if &v[..4] != b"RFB " { return None; }
        wtx.send(Message::Binary(vec![1u8, 1u8].into())).await.ok()?;
        let pick = ws_read(&mut wrx, &mut pending, 1).await?;
        if pick[0] != 1 { return None; }
        wtx.send(Message::Binary(0u32.to_be_bytes().to_vec().into())).await.ok()?;
        Some(())
    };
    if hs.await.is_none() {
        tracing::warn!(agent = %d.id, "browser RFB handshake failed");
        return;
    }
    if !pending.is_empty() && tw.write_all(&pending).await.is_err() {
        return;
    }
    let mut holder = d.holder_tx.subscribe();

    let up = async {
        while let Some(Ok(msg)) = wrx.next().await {
            match msg {
                Message::Binary(b) => { if tw.write_all(&b).await.is_err() { break; } }
                Message::Text(t) => { if tw.write_all(t.as_bytes()).await.is_err() { break; } }
                Message::Close(_) => break,
                _ => {}
            }
        }
    };
    let down = async {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match tr.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => { if wtx.send(Message::Binary(buf[..n].to_vec().into())).await.is_err() { break; } }
            }
        }
    };
    // A control session ends the moment control is handed back to the agent.
    let revoked = async {
        if !control { return std::future::pending::<()>().await; }
        loop {
            if *holder.borrow() == Holder::Agent { break; }
            if holder.changed().await.is_err() { break; }
        }
    };
    tokio::select! { _ = up => {}, _ = down => {}, _ = revoked => { tracing::info!(agent = %d.id, "control returned to agent, closing control stream"); } }
}

async fn ws_read(rx: &mut futures_util::stream::SplitStream<WebSocket>, buf: &mut Vec<u8>, n: usize) -> Option<Vec<u8>> {
    while buf.len() < n {
        match rx.next().await? .ok()? {
            Message::Binary(b) => buf.extend_from_slice(&b),
            Message::Close(_) => return None,
            _ => {}
        }
    }
    Some(buf.drain(..n).collect())
}

/// Client side of RFB 3.8 VNC authentication against x11vnc.
async fn vnc_login(tcp: &mut TcpStream, pw: &str) -> anyhow::Result<()> {
    use des::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
    let mut ver = [0u8; 12];
    tcp.read_exact(&mut ver).await?;
    anyhow::ensure!(&ver[..4] == b"RFB ", "not a VNC server");
    tcp.write_all(b"RFB 003.008\n").await?;
    let n = tcp.read_u8().await? as usize;
    anyhow::ensure!(n > 0, "server refused connection");
    let mut types = vec![0u8; n];
    tcp.read_exact(&mut types).await?;
    anyhow::ensure!(types.contains(&2), "server does not offer VNC auth: {types:?}");
    tcp.write_u8(2).await?;
    let mut chal = [0u8; 16];
    tcp.read_exact(&mut chal).await?;
    let mut key = [0u8; 8];
    for (i, b) in pw.bytes().take(8).enumerate() {
        key[i] = b.reverse_bits(); // VNC's DES quirk: bit-reversed key bytes
    }
    let cipher = des::Des::new_from_slice(&key).map_err(|e| anyhow::anyhow!("des: {e}"))?;
    for blk in chal.chunks_mut(8) {
        let mut g = GenericArray::clone_from_slice(blk);
        cipher.encrypt_block(&mut g);
        blk.copy_from_slice(&g);
    }
    tcp.write_all(&chal).await?;
    let res = tcp.read_u32().await?;
    anyhow::ensure!(res == 0, "VNC auth rejected");
    Ok(())
}
