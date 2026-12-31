#!/usr/bin/env python3
"""Valida seleção do SDK, origem e SHA, sem baixar nada nem abrir um contêiner."""
import copy
import importlib.util
import sys
from pathlib import Path
sys.dont_write_bytecode = True
path = Path(__file__).resolve().parents[1] / "data/dev/flutter.py"
spec = importlib.util.spec_from_file_location("wind_flutter", path)
sdk = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sdk)
sample = {
    "base_url": sdk.BASE,
    "current_release": {"stable": "commit"},
    "releases": [{
        "hash": "commit", "channel": "stable", "dart_sdk_arch": "x64",
        "archive": "stable/linux/flutter_linux_3.50.4-stable.tar.xz",
        "sha256": "a" * 64, "version": "3.50.4"
    }]
}
assert sdk.select_release(sample, "x64").get("sha256") == "a" * 64


def rejected(data, arch="x64"):
    try:
        sdk.select_release(data, arch)
    except RuntimeError:
        return
    raise AssertionError("unsafe metadata was accepted")


for key, value in [
    ("archive", "https://example.org/untrusted.tar.xz"),
    ("archive", "stable/linux/../escape.tar.xz"),
    ("sha256", "not-a-sha"),
    ("channel", "beta"),
]:
    bad = copy.deepcopy(sample)
    bad["releases"][0][key] = value
    rejected(bad)
bad = copy.deepcopy(sample)
bad["base_url"] = "https://example.org"
rejected(bad)
rejected(sample, "arm64")
rejected(sample, "unsupported")
print("Flutter: stable release, trusted origin, safe archive path and SHA-256 checked.")
