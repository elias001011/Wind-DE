# Executado de dentro do contêiner, sem privilégios, só ao preparar ou atualizar.
# O SDK está na pasta pessoal separada do ambiente; o projeto fica de fora.
import hashlib
import json
import os
import platform
import re
import signal
import sys
import tarfile
import tempfile
from pathlib import Path
from urllib.request import urlopen

BASE = "https://storage.googleapis.com/flutter_infra_release/releases"
META = BASE + "/releases_linux.json"


def safe_dir(path):
    if path.is_symlink():
        raise RuntimeError("SDK directory is a symbolic link")
    path.mkdir(mode=0o700, exist_ok=True)
    if not path.is_dir():
        raise RuntimeError("SDK directory is not a directory")
    return path


def select_release(data, arch):
    if arch not in ("x64", "arm64"):
        raise RuntimeError("No official Flutter SDK for this architecture")
    stable = data["current_release"]["stable"]
    selected = next(
        (r for r in data["releases"] if r["hash"] == stable
         and r["channel"] == "stable" and r.get("dart_sdk_arch", "x64") == arch),
        None,
    )
    if selected is None:
        raise RuntimeError("Official stable Flutter SDK not available for this architecture")
    archive, checksum = selected["archive"], selected["sha256"]
    if not re.fullmatch(r"stable/linux/flutter_linux_[A-Za-z0-9._-]+-stable\.tar\.xz", archive):
        raise RuntimeError("Unexpected Flutter archive path")
    if not re.fullmatch(r"[0-9a-f]{64}", checksum):
        raise RuntimeError("Missing valid Flutter SHA-256")
    # Não confia em uma URL alternativa fornecida pelo índice.
    if data["base_url"] != BASE:
        raise RuntimeError("Unexpected Flutter archive origin")
    return selected


def install():
    arch = {"x86_64": "x64", "aarch64": "arm64"}.get(platform.machine())
    if not arch:
        raise RuntimeError("No official Flutter SDK for this architecture")
    with urlopen(META, timeout=30) as source:
        data = json.loads(source.read(8 * 1024 * 1024))
    selected = select_release(data, arch)
    archive, checksum = selected["archive"], selected["sha256"]
    home = Path.home()
    if home.is_symlink() or not home.is_dir():
        raise RuntimeError("Unsafe environment home")
    sdk = safe_dir(home / ".wind-sdk")
    releases = safe_dir(sdk / "releases")
    version = releases / checksum
    current = sdk / "current"
    if current.exists() and not current.is_symlink():
        raise RuntimeError("Current SDK path already exists")
    if version.is_symlink():
        raise RuntimeError("SDK version is a symbolic link")
    if not (version / "bin/flutter").is_file():
        if version.exists():
            raise RuntimeError("SDK version path already exists")
        with tempfile.TemporaryDirectory(prefix="download-", dir=sdk) as staging:
            staging = Path(staging)
            target = staging / "flutter.tar.xz"
            digest = hashlib.sha256()
            print("Flutter", selected["version"], "— downloading official archive", flush=True)
            with urlopen(BASE + "/" + archive, timeout=90) as source, target.open("xb") as out:
                total = 0
                next_update = 64 * 1024**2
                while chunk := source.read(1024 * 1024):
                    # SDKs are large. A hard cap avoids writing the whole disk on malformed responses.
                    total += len(chunk)
                    if total > 5 * 1024**3:
                        raise RuntimeError("Flutter archive exceeds 5 GiB")
                    digest.update(chunk)
                    out.write(chunk)
                    if total >= next_update:
                        print(total // (1024**2), "MiB", flush=True)
                        next_update += 64 * 1024**2
            if digest.hexdigest() != checksum:
                raise RuntimeError("Flutter archive SHA-256 mismatch")
            print("SHA-256 OK — extracting", flush=True)
            with tarfile.open(target, "r:xz") as bundle:
                # Python 3.13 em Debian 13: evita caminhos absolutos e links para fora da extração.
                bundle.extractall(staging, filter="data")
            extracted = staging / "flutter"
            if not (extracted / "bin/flutter").is_file():
                raise RuntimeError("Flutter executable missing")
            extracted.rename(version)
    # A troca da versão ativa é atômica; não remove SDKs anteriores nem arquivos da pessoa.
    with tempfile.TemporaryDirectory(prefix="link-", dir=sdk) as staging:
        link = Path(staging) / "current"
        link.symlink_to(Path("releases") / checksum, target_is_directory=True)
        os.replace(link, current)
    print("Flutter", selected["version"], "— ready", flush=True)


def interrupted(_signal, _frame):
    # Durante uma parada normal, o TemporaryDirectory tem chance de remover a parte baixada.
    raise InterruptedError("Flutter preparation cancelled")


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    try:
        install()
    except Exception as exc:
        print("Flutter:", exc, file=sys.stderr, flush=True)
        sys.exit(1)
