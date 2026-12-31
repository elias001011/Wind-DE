#!/usr/bin/env python3
"""Nextcloud de mentira: responde só à busca por WebDAV. Usuário "eu", senha "teste".

Uso: nuvem-falsa.py [porta]          serve
     nuvem-falsa.py conta [porta]    cria a conta no GNOME Online Accounts da sessão (precisa do chaveiro aberto)
"""
import os
import base64
import http.server
import re
import sys
import urllib.parse

ARQUIVOS = ["Fotos/", "Fotos/Praia 2026/", "Fotos/Praia 2026/mar & sol.jpg", "Documentos/", "Documentos/contrato praia.pdf", "Notas.md"]


class H(http.server.BaseHTTPRequestHandler):
    def do_SEARCH(self):
        corpo = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        certo = self.headers.get("Authorization", "") == "Basic " + base64.b64encode(b"eu:teste").decode()
        termo = re.search(r"<d:literal>%(.*)%</d:literal>", corpo).group(1).lower()
        print("SEARCH", self.path, termo, "ok" if certo else "recusado", flush=True)
        if not certo:
            self.send_response(401)
            return self.end_headers()
        blocos = ""
        for a in ARQUIVOS:
            if termo in a.rstrip("/").split("/")[-1].lower():
                tipo = "<d:collection/>" if a.endswith("/") else ""
                blocos += f"<d:response><d:href>/remote.php/dav/files/eu/{urllib.parse.quote(a)}</d:href><d:propstat><d:prop><d:resourcetype>{tipo}</d:resourcetype></d:prop></d:propstat></d:response>"
        r = f'<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">{blocos}</d:multistatus>'.encode()
        self.send_response(207)
        self.send_header("Content-Length", str(len(r)))
        self.end_headers()
        self.wfile.write(r)

    def log_message(self, *a):
        pass


if len(sys.argv) > 1 and sys.argv[1] == "conta":
    if os.environ.get("WIND_TESTE_DESCARTAVEL") != "1":
        sys.exit("Crie contas de exemplo somente na sessão de teste descartável.")
    import dbus
    porta = sys.argv[2] if len(sys.argv) > 2 else "8098"
    m = dbus.SessionBus().get_object("org.gnome.OnlineAccounts", "/org/gnome/OnlineAccounts/Manager")
    detalhes = {"Uri": f"http://127.0.0.1:{porta}/remote.php/webdav/", "FilesEnabled": "true", "AcceptSslErrors": "false", "CalendarEnabled": "false", "ContactsEnabled": "false"}
    print(m.AddAccount("owncloud", "eu", f"eu@127.0.0.1:{porta}", dbus.Dictionary({"password": "teste"}, signature="sv"), dbus.Dictionary(detalhes, signature="ss"),
                       dbus_interface="org.gnome.OnlineAccounts.Manager"))
else:
    http.server.HTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 8098), H).serve_forever()
