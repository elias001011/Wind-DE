#!/usr/bin/env python3
"""Responde como os serviços de clima, para testar sem internet e sem chave de verdade.

Uso: clima-falso.py [porta] [quantos pedidos falham primeiro]; na sessão, WIND_CLIMA_TESTE=http://127.0.0.1:porta
Cada pedido vira uma linha na saída, para contar quantos foram.
A chave "gratis0000000000000" só abre os pedidos grátis; "completa00000000000" abre também a One Call;
"limite000000000000" responde que a conta passou do limite; qualquer outra é recusada.
"""
import http.server
import json
import math
import sys
import time
import urllib.parse

HORA, DIA, FUSO = 3600, 86400, -10800


def dia_de(t):
    return 9 <= (t + 24 * HORA) % DIA // HORA < 22


def onda(t):
    return 23 + 6 * math.sin((t + FUSO - 9 * HORA) / DIA * 2 * math.pi)


def tempo(i, t):
    codigos = [801, 500, 803, 211, 800, 804, 310]
    return [{"id": codigos[i % 7], "main": "", "description": "", "icon": "10d" if dia_de(t) else "10n"}]


tropecos = int(sys.argv[2]) if len(sys.argv) > 2 else 0


def responder(caminho, q):
    global tropecos
    if tropecos > 0:
        tropecos -= 1
        return 502, {"error": True}
    agora = int(time.time())
    hora, hoje = agora // HORA * HORA, (agora + FUSO) // DIA * DIA - FUSO
    chave = q.get("appid", [""])[0]
    if caminho.startswith("/data/"):
        if chave.startswith("limite"):
            return 429, {"cod": 429, "message": "limite"}
        pode = chave.startswith("completa") or (chave.startswith("gratis") and "/4.0/" not in caminho)
        if not pode:
            return 401, {"cod": 401, "message": "Invalid API key."}
    if caminho == "/v1/search":
        nome = q["name"][0]
        achadas = [("Paraná", -24.96, -53.46), ("Ceará", -4.13, -38.24)] if nome.lower().startswith("cascavel") else []
        return 200, {"results": [{"name": "Cascavel", "admin1": e, "country": "Brasil", "latitude": a, "longitude": o} for e, a, o in achadas]}
    if caminho == "/v1/forecast":
        horas = [hoje + i * HORA for i in range(168)]
        dias = [hoje + i * DIA for i in range(7)]
        return 200, {
            "utc_offset_seconds": FUSO,
            "current": {"temperature_2m": 23.6, "apparent_temperature": 25.2, "relative_humidity_2m": 68, "wind_speed_10m": 11.4, "weather_code": 2, "is_day": int(dia_de(agora))},
            "hourly": {"time": horas, "temperature_2m": [onda(t) for t in horas], "weather_code": [[2, 3, 61, 95, 0][i // 5 % 5] for i in range(168)],
                       "precipitation_probability": [i * 7 % 100 for i in range(168)], "wind_speed_10m": [6 + i % 14 for i in range(168)], "is_day": [int(dia_de(t)) for t in horas]},
            "daily": {"time": dias, "weather_code": [2, 61, 95, 3, 0, 45, 51], "temperature_2m_max": [29.1, 26.4, 22.0, 24.3, 28.8, 30.2, 27.5],
                      "temperature_2m_min": [17.8, 16.9, 14.2, 13.0, 15.5, 18.1, 17.0], "precipitation_probability_max": [10, 80, 95, 30, 0, 5, 45], "wind_speed_10m_max": [18, 24, 41, 20, 12, 15, 22]},
        }
    if caminho == "/data/2.5/weather":
        return 200, {"dt": agora, "timezone": FUSO, "main": {"temp": 22.4, "feels_like": 23.1, "humidity": 71}, "wind": {"speed": 3.2}, "weather": tempo(0, agora)}
    if caminho == "/data/2.5/forecast":
        passos = [hora // (3 * HORA) * 3 * HORA + (i + 1) * 3 * HORA for i in range(40)]
        return 200, {"city": {"timezone": FUSO}, "list": [
            {"dt": t, "main": {"temp": onda(t), "temp_min": onda(t) - 1, "temp_max": onda(t) + 1}, "weather": tempo(i // 3, t), "wind": {"speed": 2 + i % 6}, "pop": i * 13 % 100 / 100}
            for i, t in enumerate(passos)]}
    if caminho.startswith("/data/4.0/onecall/"):
        parte = caminho[len("/data/4.0/onecall/"):]
        base = {"lat": -24.96, "lon": -53.46, "timezone": "America/Sao_Paulo", "timezone_offset": FUSO}
        if parte == "current":
            return 200, base | {"data": [{"dt": agora, "temp": 27.8, "feels_like": 30.6, "humidity": 78, "wind_speed": 6.1, "weather": tempo(3, agora), "alerts": ["inmet-1"]}]}
        if parte == "timeline/1min":
            return 200, base | {"data": [{"dt": agora // 60 * 60 + i * 60, "precipitation": 0 if i < 14 else 1.8} for i in range(60)]}
        if parte == "timeline/1h":
            return 200, base | {"next": "https://pagina.invalid/2", "data": [
                {"dt": hora + (i + 1) * HORA, "temp": onda(hora + i * HORA), "weather": tempo(i // 4, hora + i * HORA), "wind_speed": 3 + i % 5, "pop": i * 17 % 100 / 100, "alerts": []} for i in range(20)]}
        if parte == "timeline/1day":
            return 200, base | {"next": "https://pagina.invalid/2", "data": [
                {"dt": hoje + i * DIA + 12 * HORA, "temp": {"min": 14 + i % 4, "max": 26 + i % 5}, "weather": tempo(i + 3, hoje), "wind_speed": 4 + i % 6, "pop": (90 - i * 9) / 100} for i in range(10)]}
        if parte == "alert/inmet-1":
            return 200, {"id": "inmet-1", "sender_name": "INMET", "event": "Tempestade", "start": agora - HORA, "end": agora + 9 * HORA, "tags": ["Thunderstorm"], "description": [
                {"language": "en", "description": "Heavy rain and strong winds."},
                {"language": "pt", "description": "Chuva entre 30 e 60 mm por hora, ventos intensos de 60 a 100 km/h e queda de granizo. Evite ficar debaixo de árvores e desligue os aparelhos da tomada."}]}
    return 404, {"cod": 404}


class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        codigo, r = responder(u.path, urllib.parse.parse_qs(u.query))
        corpo = json.dumps(r).encode()
        self.send_response(codigo)
        self.end_headers()
        self.wfile.write(corpo)
        print(codigo, u.path, flush=True)

    def log_message(self, *a):
        pass


if __name__ == "__main__":
    http.server.HTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 8099), H).serve_forever()
