#!/usr/bin/env python3
"""Signs a release of the agent-computer image (ed25519).

The Asyris client only installs a rootfs whose manifest.json carries a valid
signature from the key it embeds. The private key stays OUTSIDE any git repo
(default: ~/.config/asyris/agentpc-signing.key, mode 600).

  sign-release.py keygen                       # once; prints the public key (hex + Rust array)
  sign-release.py publickey                    # print the public key of the key file again
  sign-release.py manifest --version 0.1.1 --asset release/asyris-vm.tar.zst [--out release]
                                               # writes manifest.json, manifest.json.sig, SHA256SUMS
  sign-release.py verify --dir release         # re-checks manifest.json + .sig (+ asset hash with --check-asset)

manifest.json.sig = base64 (one line) of the raw 64-byte ed25519 signature over
the exact bytes of manifest.json.
"""
import argparse, base64, hashlib, json, os, subprocess, sys
from pathlib import Path

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey

DEFAULT_KEY = Path(os.environ.get("ASYRIS_SIGNING_KEY", Path.home() / ".config/asyris/agentpc-signing.key"))


def load_key(path: Path) -> Ed25519PrivateKey:
    return serialization.load_pem_private_key(path.read_bytes(), password=None)


def pub_raw(key) -> bytes:
    return key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)


def show_pub(raw: bytes):
    print("public key (hex):", raw.hex())
    print("Rust: [" + ", ".join(f"0x{b:02x}" for b in raw) + "]")


def sha256_file(p: Path):
    h, n = hashlib.sha256(), 0
    with p.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk); n += len(chunk)
    return h.hexdigest(), n


def unpacked_size(p: Path) -> int:
    out = subprocess.run(["zstd", "-dc", str(p)], stdout=subprocess.PIPE, check=True).stdout
    return len(out)


def cmd_keygen(a):
    path = Path(a.key)
    if path.exists():
        sys.exit(f"{path} exists; refusing to overwrite (use publickey to show it)")
    path.parent.mkdir(parents=True, exist_ok=True)
    key = Ed25519PrivateKey.generate()
    pem = key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as f:
        f.write(pem)
    print(f"private key written to {path} (mode 600, keep it out of git)")
    show_pub(pub_raw(key))


def cmd_publickey(a):
    show_pub(pub_raw(load_key(Path(a.key))))


def cmd_manifest(a):
    asset = Path(a.asset)
    out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
    sha, size = sha256_file(asset)
    manifest = {
        "version": a.version,
        "asset": asset.name,
        "sha256": sha,
        "size": size,
        "uncompressed_size": a.uncompressed_size or unpacked_size(asset),
    }
    body = (json.dumps(manifest, indent=2) + "\n").encode()
    (out / "manifest.json").write_bytes(body)
    sig = load_key(Path(a.key)).sign(body)
    (out / "manifest.json.sig").write_text(base64.b64encode(sig).decode() + "\n")
    (out / "SHA256SUMS").write_text(f"{sha}  {asset.name}\n")
    print(json.dumps(manifest, indent=2))
    print("signed with key", pub_raw(load_key(Path(a.key))).hex()[:16] + "…")


def cmd_verify(a):
    d = Path(a.dir)
    body = (d / "manifest.json").read_bytes()
    sig = base64.b64decode((d / "manifest.json.sig").read_text().strip())
    pub = Ed25519PublicKey.from_public_bytes(bytes.fromhex(a.pub)) if a.pub else load_key(Path(a.key)).public_key()
    pub.verify(sig, body)  # raises InvalidSignature
    m = json.loads(body)
    if a.check_asset:
        sha, size = sha256_file(d / m["asset"])
        assert (sha, size) == (m["sha256"], m["size"]), "asset does not match the manifest"
    print("signature OK", "(asset OK)" if a.check_asset else "")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    for name, fn in (("keygen", cmd_keygen), ("publickey", cmd_publickey), ("manifest", cmd_manifest), ("verify", cmd_verify)):
        s = sub.add_parser(name); s.set_defaults(fn=fn); s.add_argument("--key", default=str(DEFAULT_KEY))
        if name == "manifest":
            s.add_argument("--version", required=True); s.add_argument("--asset", required=True)
            s.add_argument("--out", default="release"); s.add_argument("--uncompressed-size", type=int)
        if name == "verify":
            s.add_argument("--dir", default="release"); s.add_argument("--pub"); s.add_argument("--check-asset", action="store_true")
    a = p.parse_args(); a.fn(a)


if __name__ == "__main__":
    main()
