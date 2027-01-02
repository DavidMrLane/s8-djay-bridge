#!/bin/bash
# Abre djay Pro y el S8 bridge.
cd "$(dirname "$0")" || exit 1
pkill -f "target/release/s8-djay-bridge" 2>/dev/null
open -a "djay Pro"
sleep 3
if [ ! -x ./target/release/s8-djay-bridge ]; then
  echo "Falta compilar el bridge. Usa Recompilar bridge."
  read -r -p "Presiona Enter para cerrar."
  exit 1
fi
S8_PERFORMER_DISPLAY=1 ./target/release/s8-djay-bridge
