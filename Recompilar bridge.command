#!/bin/bash
# Recompila el S8 bridge y lo vuelve a abrir.
cd "$(dirname "$0")" || exit 1
echo "Cerrando el bridge si está abierto…"
pkill -f "target/release/s8-djay-bridge" 2>/dev/null
sleep 1
echo "Compilando…"
if ! cargo build --release; then
  echo
  echo "La compilación falló. Revisa el error de arriba."
  read -r -p "Presiona Enter para cerrar."
  exit 1
fi
echo
echo "Abriendo el bridge…"
S8_PERFORMER_DISPLAY=1 ./target/release/s8-djay-bridge
