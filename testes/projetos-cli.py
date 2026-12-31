#!/usr/bin/env python3
"""Teste local de integração: ./testes/projetos-cli.py caminho/para/wind-shell.

Nenhum aplicativo real é aberto; os dois lançadores falsos guardam o diretório e
cada argumento, e as preferências ficam numa pasta temporária.
"""
import json
import os
import pathlib
import stat
import subprocess
import sys
import tempfile
import time


def wait_log(path):
    for _ in range(100):
        if path.exists() and path.read_bytes().endswith(b"\0"):
            return path.read_bytes().rstrip(b"\0").split(b"\0")
        time.sleep(0.02)
    raise AssertionError("o lançador não escreveu os argumentos")


def test(binary):
    with tempfile.TemporaryDirectory(prefix="wind-project-cli-") as tmp:
        root = pathlib.Path(tmp)
        project = root / "projeto com espaços; $(touch invasor) 'aspas'"
        project.mkdir()
        # Mesmo se o PATH da pessoa tiver ".", uma pasta não escolhe o executável.
        malicious = project / "code"
        malicious.write_text('#!/bin/sh\ntouch invasor\n')
        malicious.chmod(0o755)
        bin_dir = root / "bin"
        bin_dir.mkdir()
        for name in ("code", "xdg-terminal-exec"):
            script = bin_dir / name
            script.write_text('#!/bin/sh\nprintf \'%s\\000\' "$PWD" "$@" > "$WIND_PROJECT_LOG"\n')
            script.chmod(0o755)
        log = root / "args"
        config = root / "config"
        env = {
            **os.environ,
            "PATH": f".:{bin_dir}",
            "XDG_CONFIG_HOME": str(config),
            "WIND_PROJECT_LOG": str(log),
            "DBUS_SESSION_BUS_ADDRESS": f"unix:path={root}/nenhum-barramento",
        }
        call = [str(binary), "projeto"]
        path = os.fsencode(project)
        subprocess.run([*call, "codigo", project.as_uri()], env=env, cwd=project, check=True, timeout=5)
        assert wait_log(log) == [path, path]
        assert not (project / "invasor").exists()
        log.unlink()
        subprocess.run([*call, "terminal", str(project)], env=env, check=True, timeout=5)
        assert wait_log(log) == [path, b"--dir=" + path]
        history = config / "wind" / "projetos.json"
        saved = history.read_bytes()
        entries = json.loads(saved)
        assert len(entries) == 1
        assert bytes(entries[0]["folder"]) == path
        assert entries[0]["tool"] == "Terminal"
        assert stat.S_IMODE(history.stat().st_mode) == 0o600
        # Falta de editor ou URI remota não adiciona nada.
        (bin_dir / "code").unlink()
        assert subprocess.run([*call, "codigo", str(project)], env=env, timeout=5).returncode != 0
        assert subprocess.run([*call, "terminal", "smb://host/project"], env=env, timeout=5).returncode != 0
        assert history.read_bytes() == saved


if __name__ == "__main__":
    test(pathlib.Path(sys.argv[1]).resolve(strict=True))
    print("Projetos: caminhos, terminal, segurança dos argumentos e lista particular OK.")
