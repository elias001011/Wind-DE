# Não usar fora da sessão headless iniciada por iniciar.sh e de uma conta descartável.
[ "${WIND_TESTE_DESCARTAVEL:-}" = 1 ] && [ -n "${WIND_TEST_DIR:-}" ] &&
    [ "${XDG_RUNTIME_DIR:-}" = "$WIND_TEST_DIR/run" ] && [ -d "$WIND_TEST_DIR" ] &&
    [ ! -L "$WIND_TEST_DIR" ] && [ -O "$WIND_TEST_DIR" ] && [ -S "$XDG_RUNTIME_DIR/wayland-0" ] || {
    echo "Abra a sessão de teste descartável e carregue o arquivo env indicado por iniciar.sh." >&2
    exit 2
}
