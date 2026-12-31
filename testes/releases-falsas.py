#!/usr/bin/env python3
"""Imita os endereços de download das releases do GitHub, para testar o repositório apt sem publicar nada.

Uso: releases-falsas.py <pasta> [porta] [certificado.pem]
A pasta tem uma subpasta por release, com os arquivos dela, e um arquivo "ultima" com o nome da mais nova.
/dono/projeto/releases/latest/download/X leva a releases/download/<ultima>/X, que leva a outro endereço com
assinatura e prazo na consulta, como lá. Um caminho escrito de outro jeito dá 404. Cada pedido vira uma linha.
"""
import http.server
import pathlib
import re
import ssl
import sys

raiz, porta = pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2]) if len(sys.argv) > 2 else 8098
esquema = "https" if len(sys.argv) > 3 else "http"


class Servidor(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        def segmento(s):
            return s not in (".", "..") and bool(re.fullmatch(r"[\w.-]+", s))

        def arquivo(tag, nome):
            if segmento(tag) and segmento(nome):
                p = (raiz / tag / nome).resolve()
                if p.is_relative_to(raiz) and p.is_file():
                    return p
            return None

        ultima = (raiz / "ultima").read_text().strip()
        corpo, destino, encontrado = b"", None, False
        # Use only the known loopback authority, never the untrusted Host header.
        host = self.headers.get("Host")
        aqui = f"{esquema}://{'localhost' if host == f'localhost:{porta}' else '127.0.0.1'}:{porta}"
        if m := re.fullmatch(r"(/[\w.-]+/[\w.-]+/releases)/latest/download/([\w.-]+)", self.path):
            if arquivo(ultima, m[2]):
                destino = f"{aqui}{m[1]}/download/{ultima}/{m[2]}"
        elif (m := re.fullmatch(r"/[\w.-]+/[\w.-]+/releases/download/([\w.-]+)/([\w.-]+)", self.path)) and arquivo(m[1], m[2]):
            destino = f"{aqui.replace('localhost', '127.0.0.1')}/objetos/1/{m[1]}/{m[2]}?sp=r&sig=a%2Bb%3D&rscd=attachment%3B+filename%3D{m[2]}"
        elif m := re.fullmatch(r"/objetos/1/([\w.-]+)/([\w.-]+)\?sp=r&sig=a%2Bb%3D&.*", self.path):
            if p := arquivo(m[1], m[2]):
                corpo = p.read_bytes()
                encontrado = True
        status = 302 if destino else 200 if encontrado else 404
        print(status, self.path.split("?")[0], flush=True)
        self.send_response(status)
        if destino:
            self.send_header("Location", destino)
        self.send_header("Content-Length", str(len(corpo)))
        self.end_headers()
        self.wfile.write(corpo)

    def log_message(self, *_):
        pass


s = http.server.ThreadingHTTPServer(("127.0.0.1", porta), Servidor)
if esquema == "https":
    c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    c.load_cert_chain(sys.argv[3])
    s.socket = c.wrap_socket(s.socket, server_side=True)
s.serve_forever()
