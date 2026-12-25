#!/usr/bin/env python3
# Responde como o serviço de clima, para testar sem internet.
# Uso: clima-falso.py [porta]; na sessão, WIND_CLIMA_TESTE=http://127.0.0.1:porta
import http.server, json, sys, urllib.parse

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = urllib.parse.parse_qs(u.query)
        if u.path == "/cidades":
            nome = q["name"][0]
            achadas = [("Paraná", -24.96, -53.46), ("Ceará", -4.13, -38.24)] if nome.lower().startswith("cascavel") else []
            r = {"results": [{"name": "Cascavel", "admin1": e, "country": "Brasil", "latitude": a, "longitude": o} for e, a, o in achadas]}
        else:
            r = {"current": {"temperature_2m": 23.6, "weather_code": 2, "is_day": 1},
                 "daily": {"temperature_2m_max": [29.1], "temperature_2m_min": [17.8]}}
        corpo = json.dumps(r).encode()
        self.send_response(200)
        self.end_headers()
        self.wfile.write(corpo)

    def log_message(self, *a):
        print(self.path, flush=True)

http.server.HTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 8099), H).serve_forever()
