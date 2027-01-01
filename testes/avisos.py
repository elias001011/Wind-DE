#!/usr/bin/python3
"""Testa os avisos numa sessão aberta por iniciar.sh (1920x1080): respostas do serviço e o que aparece na tela."""
import os
import subprocess
import time
from pathlib import Path

if os.environ.get("WIND_TESTE_DESCARTAVEL") != "1" or not os.environ.get("WIND_TEST_DIR"):
    raise SystemExit("Use a sessão descartável de testes")
test_dir = Path(os.environ["WIND_TEST_DIR"])

from gi.repository import Gio, GLib

N = "org.freedesktop.Notifications"
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
signals = []
bus.signal_subscribe(N, N, None, None, None, 0, lambda _c, _s, _p, _i, name, args: signals.append((name, *args.unpack())))
fails = 0


def call(method, args=None, conn=bus):
    return conn.call_sync(N, "/org/freedesktop/Notifications", N, method, args, None, 0, 5000).unpack()


def notify(title="Teste", body="", replaces=0, actions=(), hints=None, timeout=-1, icon="", app="teste", conn=bus):
    return call("Notify", GLib.Variant("(susssasa{sv}i)", (app, replaces, icon, title, body, list(actions), hints or {}, timeout)), conn)[0]


def wait(seconds):
    end = time.time() + seconds
    while time.time() < end:
        GLib.MainContext.default().iteration(False)
        time.sleep(0.02)


def shown(y=950):
    """O canto acima da ilha está preto (há um aviso ali)?"""
    out = subprocess.run(["grim", "-g", f"1530,{y} 1x1", "-t", "ppm", "-"], capture_output=True).stdout
    return max(out[-3:]) < 60


def click(x, y):
    subprocess.run(["pt", str(x), str(y)])


def check(name, ok):
    global fails
    fails += not ok
    print("certo " if ok else "ERRADO", name, flush=True)


def clear():
    for i in range(1, 400):
        call("CloseNotification", GLib.Variant("(u)", (i,)))
    wait(0.3)
    signals.clear()


def toggle_quiet():
    subprocess.run(["wind-shell", "notificacoes"])
    wait(0.8)
    click(1860, 962)
    wait(0.3)
    subprocess.run(["wtype", "-k", "Escape"])
    subprocess.run(["wtype", "-k", "Escape"])
    wait(0.4)


def conf():
    try:
        return open(os.path.join(os.environ["XDG_CONFIG_HOME"], "wind/wind.conf")).read()
    except OSError:
        return ""


subprocess.run(["pt", "900", "200", "none"])
clear()
if "nao_perturbe=true" in conf():  # sobra de um teste interrompido
    toggle_quiet()
check("capacidades", {"actions", "body", "body-markup"} <= set(call("GetCapabilities")[0]))
check("tela limpa no começo", not shown())
a = notify("Um", "corpo")
wait(0.6)
check("aviso aparece", shown())
b = notify("Dois", replaces=a)
check("substituir mantém o número", a == b)
c = notify("Três")
check("novo aviso tem outro número", c != b)
call("CloseNotification", GLib.Variant("(u)", (c,)))
wait(0.3)
check("fechar pelo aplicativo avisa com motivo 3", ("NotificationClosed", c, 3) in signals)
clear()

# Outro cliente no mesmo barramento não toma os avisos nem recebe os sinais do primeiro.
other = Gio.DBusConnection.new_for_address_sync(os.environ["DBUS_SESSION_BUS_ADDRESS"],
    Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None)
other_signals = []
other.signal_subscribe(N, N, None, None, None, 0,
    lambda _c, _s, _p, _i, name, args: other_signals.append((name, *args.unpack())))
a = notify("Primeiro cliente")
b = notify("Segundo cliente", replaces=a, conn=other)
check("outro cliente não substitui aviso", a != b)
call("CloseNotification", GLib.Variant("(u)", (a,)), other)
wait(0.3)
check("outro cliente não fecha aviso", ("NotificationClosed", a, 3) not in signals)
call("CloseNotification", GLib.Variant("(u)", (a,)))
wait(0.3)
check("fechar aviso é exclusivo de quem enviou", ("NotificationClosed", a, 3) in signals and ("NotificationClosed", a, 3) not in other_signals)
other.close_sync(None)
wait(0.2)
check("outro programa não substitui aviso de quem já saiu", notify("Outro nome", replaces=b, app="outro") != b)
check("o mesmo programa, aberto de novo, substitui", notify("De volta", replaces=b) == b)
clear()
ids = []
for text in ("10%", "20%", "30%"):
    extra = ["-r", ids[-1]] if ids else []
    ids.append(subprocess.run(["notify-send", "-p", "-e", "-t", "2000", *extra, "Volume", text], capture_output=True, text=True).stdout.strip())
check("notify-send -r troca o aviso anterior", len(set(ids)) == 1 and ids[0].isdigit())
wait(3)
clear()

# Tempo na tela.
notify("Curto", timeout=2000)
wait(0.7)
on = shown()
wait(2.2)
check("some no tempo pedido e continua na lista", on and not shown() and not signals)
clear()
t = notify("Passageiro", timeout=2000, hints={"transient": GLib.Variant("b", True)})
wait(2.8)
check("passageiro fecha com motivo 1", ("NotificationClosed", t, 1) in signals)
notify("Urgente", timeout=2000, hints={"urgency": GLib.Variant("y", 2)})
wait(3.5)
check("urgente fica até fechar", shown())
clear()

# Cliques.
d = notify("Com ação", actions=["default", "Abrir"])
wait(0.6)
click(1650, 950)
wait(0.5)
names = [s[0] for s in signals]
check("clique chama a ação padrão, com licença de foco antes", ("ActionInvoked", d, "default") in signals)
check("licença de foco", names.index("ActivationToken") < names.index("ActionInvoked") if "ActivationToken" in names else False)
check("e fecha o aviso", ("NotificationClosed", d, 2) in signals)
clear()
e = notify("Botões", actions=["sim", "Sim", "nao", "Não"])
wait(0.6)
click(1800, 953)
wait(0.5)
check("botão chama a ação dele", ("ActionInvoked", e, "nao") in signals)
clear()

# Dados com defeito não derrubam nada.
bad = GLib.Variant("(iiibiiay)", (5000, 5000, 20000, True, 8, 4, b"xx"))
notify("Imagem falsa", "a < b & <b>c", hints={"image-data": bad, "urgency": GLib.Variant("s", "alta")}, icon="/etc/passwd")
notify("", "", app="")
notify("x" * 100000, "<" * 100000)
good = GLib.Variant("(iiibiiay)", (2, 2, 8, True, 8, 4, bytes([255, 0, 0, 255] * 4)))
notify("Imagem certa", hints={"image-data": good})
wait(0.5)
check("continua no ar depois de dados ruins", call("GetServerInformation")[0] == "Wind")
clear()
for i in range(120):
    last = notify(f"Muitos {i}")
wait(0.5)
gone = [s for s in signals if s[0] == "NotificationClosed" and s[2] == 1]
check("guarda 50 e solta os mais antigos", len(gone) == 70)
clear()

# Tela cheia e não perturbe.
terminal = subprocess.Popen(["foot", "-F", "sleep", "9"], stderr=subprocess.DEVNULL)
wait(1.5)
notify("No jogo", hints={"urgency": GLib.Variant("y", 2)})
wait(0.8)
subprocess.run(["grim", str(test_dir / "avisos-cheia.png")])
# O terminal também é escuro: confere pela falta de aviso logo que a tela cheia acaba.
terminal.terminate()
terminal.wait(timeout=5)
wait(0.8)
check("nada aparece sobre a tela cheia", not shown())
clear()
toggle_quiet()
notify("Calado")
wait(0.7)
quiet = not shown()
notify("Urgente", hints={"urgency": GLib.Variant("y", 2)})
wait(0.7)
check("não perturbe cala os comuns e deixa os urgentes", quiet and shown())
check("não perturbe fica guardado", "nao_perturbe=true" in conf())
clear()
toggle_quiet()
print("tudo certo" if not fails else f"{fails} erro(s)")
raise SystemExit(bool(fails))
