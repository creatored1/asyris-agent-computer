# Asyris agent computer (PoC)

A real Linux computer for Asyris ghosts. Each ghost gets its own desktop
(own X display, own Linux user + home, Chromium, terminal, Mousepad,
LibreOffice, a PDF and image viewer) on **one shared machine**. The session matches the Asyris box desktop: xfwm4 + picom + a dark
bottom panel and the same wallpaper, at **1920×1200** by default (overridable
with `AGENTPC_WIDTH` / `AGENTPC_HEIGHT` or per-desktop `width`/`height`).
The agent sees and drives the desktop through an HTTP API; the user
watches it live and can take over control.

```
 Asyris (Tauri/Rust)  ──HTTP+token──►  asyris-agentpc (Rust/axum, :8797)
   ghost card iframe ──ws+ticket──►      ├─ /agents/{id}/screenshot|action|exec|open|control
                                         ├─ /agents/{id}/vnc  (ws ⇄ x11vnc, proxy does VNC auth)
                                         └─ per ghost:  Xvfb :N ─ XFCE session ─ x11vnc(view) + x11vnc(ctl)
                                                        uid agent-<id>, /home/agent-<id>, X cookie
```


## Screenshots

The agent desktop is built to look like the Asyris box (xfwm4, picom, dark panel, same wallpaper). Apps such as LibreOffice and Mousepad are preinstalled.

![Box desktop vs agent desktop after the restyle](proof/compare-box-vs-mira-after-preview.png)

![LibreOffice Writer and Mousepad on an agent desktop](proof/mira-office-and-editor.png)

## Run

**Container** (Docker / Podman / WSL2):
```bash
cp .env.example .env   # set AGENTPC_TOKEN
docker compose up -d --build
```

**Directly on a Linux host** (what this PoC was tested with):
```bash
sudo apt-get install -y xvfb x11vnc xdotool xclip xauth dbus-x11 xfwm4 xfce4-panel \
     xfce4-terminal picom hsetroot thunar chromium novnc fonts-dejavu fonts-noto-core \
     xdg-utils mousepad ristretto atril \
     libreoffice-writer libreoffice-calc libreoffice-impress libreoffice-gtk3 libreoffice-l10n-ru \
     nodejs npm python3 python3-pip python3-venv \
     ffmpeg zip unzip p7zip-full xz-utils zstd
sudo AGENTPC_ISOLATION=users ./scripts/start-local.sh   # token is generated into .token
```

## Try it
```bash
T=$(cat .token); A=http://127.0.0.1:8797; H=(-H "Authorization: Bearer $T" -H 'content-type: application/json')
curl "${H[@]}" -XPOST $A/agents -d '{"id":"mira"}'                       # new desktop
curl "${H[@]}" -XPOST $A/agents/mira/open -d '{"app":"browser","url":"https://ru.wikipedia.org"}'
curl "${H[@]}" "$A/agents/mira/screenshot?max_width=1024" -o shot.png     # X-Screen-Size header = real size
curl "${H[@]}" -XPOST $A/agents/mira/action -d '{"action":"click","x":550,"y":150}'
curl "${H[@]}" -XPOST $A/agents/mira/action -d '{"action":"type","text":"Привет"}'
curl "${H[@]}" -XPOST $A/agents/mira/action -d '{"action":"key","keys":"enter"}'
curl "${H[@]}" -XPOST $A/agents/mira/exec -d '{"cmd":"uname -a","timeout_s":10}'
curl "${H[@]}" -XPOST $A/agents/mira/control -d '{"holder":"user"}'      # agent paused (423)
curl "${H[@]}" -XPOST $A/agents/mira/ticket                               # → viewer_url /view/mira?ticket=…
curl "${H[@]}" $A/status                                                  # CPU/RAM/disk + desktops (PSS MB)
curl "${H[@]}" -XDELETE "$A/agents/mira?purge=true"
python3 demo/agent_loop.py              # scripted two-desktop demo → proof/run-*.png
python3 demo/agent_loop.py --llm "…"    # real model loop when ANTHROPIC_API_KEY / OPENAI_API_KEY is set
```

## API

| Method | Path | Body / query |
|---|---|---|
| GET | `/health` | no auth |
| GET | `/status` | machine CPU/RAM/disk/load + desktops with PSS memory |
| GET/POST | `/agents` | `{id, width?, height?}` — id `[a-z0-9-]{1,24}` |
| GET/DELETE | `/agents/{id}` | `?purge=true` also deletes the user + home |
| GET | `/agents/{id}/screenshot` | `scale`, `max_width`, `format=png\|jpeg`, `cursor=true` |
| POST | `/agents/{id}/action` | `{action: mouse_move\|click\|double_click\|right_click\|drag\|scroll\|type\|key\|cursor_position\|wait, …}` |
| POST | `/agents/{id}/input/{action}` | same, action in the path |
| POST | `/agents/{id}/exec` | `{cmd, timeout_s?=30, background?}` — runs as the ghost's user |
| GET/PUT/DELETE | `/agents/{id}/files` | `?path=` (`~` and relative paths = the ghost's home). GET: a file's bytes (`X-File-Size`) or a folder as JSON `{entries:[{name,type,size,mtime}]}`; PUT: body = bytes, `append=true` to append, parent folders are created, up to 64 MiB; DELETE: `recursive=true` for folders (never the home folder). Runs as the ghost's Linux user, so the OS enforces the sandbox. **423** while the user holds control |
| POST | `/agents/{id}/open` | `{app: browser\|terminal\|files, url?}` |
| POST | `/agents/{id}/control` | `{holder: user\|agent}` — while `user`, input/exec return **423** |
| POST | `/agents/{id}/ticket` | 5-min ticket for the live view |
| GET (ws) | `/agents/{id}/vnc` | `?ticket=…&mode=view\|control` (control only while the user holds it) |
| GET | `/view/{id}` | noVNC viewer page (`?ticket=…&mode=…`, `postMessage` to switch mode) |

Auth: `Authorization: Bearer $AGENTPC_TOKEN` everywhere except `/health`, static
files and the viewer page; the websocket takes a ticket so the token never
reaches a browser.


## Distribution (WSL2 rootfs)

The Windows client does **not** ship this image inside the installer. For a user
whose plan includes the agent computer (Pro) it downloads the rootfs and imports it
as the WSL2 distro `AsyrisAgents`. The artifact is a plain rootfs tar (not a Docker
image tar) compressed with zstd, published with each GitHub release:

- `asyris-vm.tar.zst` — the rootfs
- `manifest.json` — `{version, asset, sha256, size, uncompressed_size}`
- `manifest.json.sig` — base64 of the raw 64-byte **ed25519 signature over the exact bytes of `manifest.json`**
- `SHA256SUMS`

at `https://github.com/creatored1/asyris-agent-computer/releases/latest/download/<asset>`.

The client embeds the public key and **refuses** a manifest without a valid
signature (the manifest carries the asset's sha256, so the signature covers the
image). Sign a release with `scripts/sign-release.py`; the private key lives outside
any git repo (`~/.config/asyris/agentpc-signing.key`, mode 600 — back it up, there is
no other copy):

```bash
python3 scripts/sign-release.py keygen            # once; prints the public key to embed in the client
python3 scripts/sign-release.py manifest --version 0.1.1 --asset release-0.1.1/asyris-vm.tar.zst --out release-0.1.1
python3 scripts/sign-release.py verify --dir release-0.1.1 --check-asset
gh release create v0.1.1 release-0.1.1/{asyris-vm.tar.zst,manifest.json,manifest.json.sig,SHA256SUMS}
```

Inside the image:

- `/etc/wsl.conf` (from `etc/wsl.conf`) turns **off** the Windows drive automount, interop and
  Windows `PATH`, so a ghost cannot read `C:\` through `/mnt/c` or start Windows programs.
- `/usr/local/bin/asyris-agentpc-launch` (from `scripts/asyris-agentpc-launch`) holds every
  `AGENTPC_*` default (a rootfs export carries no Docker `ENV`). The client starts it as root with
  the token on stdin: `wsl -d AsyrisAgents -u root --exec /bin/sh -c "…asyris-agentpc-launch"`.

Manual import (no client): `zstd -d asyris-vm.tar.zst -o asyris-vm.tar`, then
`wsl --import AsyrisAgents "$env:LOCALAPPDATA\Asyris\vm" asyris-vm.tar --version 2`
(`wsl --import` takes only plain or gzip tar).

Build the image and the rootfs on a Linux host (`buildah export` does not exist; mount and tar):

```bash
sudo buildah build --format docker --layers --isolation chroot \
  -t localhost/asyris/agent-computer:dev -f Dockerfile .
cid=$(sudo buildah from localhost/asyris/agent-computer:dev)
mnt=$(sudo buildah mount "$cid")
sudo tar --numeric-owner -C "$mnt" -cf - . | zstd -T0 -10 -o release-0.1.1/asyris-vm.tar.zst
sudo buildah umount "$cid" && sudo buildah rm "$cid"
```

`scripts/test-files.sh` is a smoke test of the files API against a running service
(`AGENTPC_URL`, `AGENTPC_TOKEN`).

**Plan gate.** The agent computer is a Pro feature. While this repository's releases are
public, the gate is enforced by the Asyris client (signed entitlement pass) and the image
is downloadable by anyone who finds it. To make the gate server-enforced, make the repo
private and give the Asyris API a read token (`ASYRIS_AGENT_COMPUTER_GITHUB_TOKEN`): its
`GET /api/agent-computer/release` then hands out the manifest and a short-lived download URL
to Pro accounts only.

## Files
- `service/` — Rust control service (`api.rs` routes, `desktop.rs` lifecycle/exec/input, `screen.rs` native X screenshots, `vnc.rs` ws⇄VNC proxy with server-side VNC auth, `sys.rs` metrics)
- `scripts/session.sh` — per-ghost desktop (xfwm4 + picom + panel, box-like appearance from `skel/`), `scripts/bin/agent-browser` — Chromium wrapper, `scripts/start-local.sh`
- `web/viewer.html` — noVNC live view (view / control)
- `demo/agentpc.py`, `demo/agent_loop.py`, `demo/tools.json` — client, agent loop, LLM tool schema
- `Dockerfile`, `compose.yaml` — the image; `skel/` — desktop appearance, panel launchers, default apps
- `release*/` — built rootfs and signed manifests (not committed)
- `etc/wsl.conf`, `scripts/asyris-agentpc-launch`, `scripts/sign-release.py`, `scripts/test-files.sh` — WSL hardening, launcher, release signing, files-API smoke test
- `INTEGRATION.md` — how this goes into Asyris
- `proof/` — screenshots from the test run
