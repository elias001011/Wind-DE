#!/usr/bin/env python3
"""Refaz licencas/terceiros.txt: o que entra dentro do programa e as licenças de cada parte.
Rode depois de mudar o Cargo.lock: cargo metadata --format-version 1 --locked | licencas/gerar.py"""
import json, pathlib, sys

packages = [p for p in json.load(sys.stdin)["packages"] if p["source"]]
packages.sort(key=lambda p: (p["name"], p["version"]))
texts, used = {}, {}
for p in packages:
    folder = pathlib.Path(p["manifest_path"]).parent
    for f in sorted(folder.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")):
            text = "\n".join(l.rstrip() for l in f.read_text(errors="replace").strip().splitlines())
            key = " ".join(text.split())
            texts.setdefault(key, text)
            used.setdefault(key, []).append(p["name"])

out = ["Bibliotecas que entram dentro do programa da Wind, com as licenças de cada uma.", ""]
has = {name for names in used.values() for name in names}
for p in packages:
    # Quem não traz o texto da licença aparece com os autores.
    who = "" if p["name"] in has or not p["authors"] else f" ({', '.join(a.split(' <')[0] for a in p['authors'])})"
    out.append(f"{p['name']} {p['version']}: {p['license']}{who}")
for key, text in texts.items():
    out += ["", "=" * 78, "Vale para: " + ", ".join(sorted(set(used[key]))), "", text]
pathlib.Path(__file__).with_name("terceiros.txt").write_text("\n".join(out) + "\n")
none = [p["name"] for p in packages if p["name"] not in has]
print(f"{len(packages)} bibliotecas, {len(texts)} textos. Sem texto próprio: {', '.join(none) or 'nenhuma'}", file=sys.stderr)
