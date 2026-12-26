#!/bin/bash
# Abre el bridge y graba lo que djay manda al S8 y lo que djay escribe en el registro de macOS,
# para buscar sus avisos y errores. No cambia nada en la Mac. Ctrl+C para terminar.
cd "$(dirname "$0")" || exit 1
pkill -f "target/release/s8-djay-bridge" 2>/dev/null
sleep 1
/usr/bin/log stream --style compact --level info --process "djay Pro" > djay-macos-log.txt 2>&1 &
LOG_PID=$!
trap 'kill $LOG_PID 2>/dev/null' EXIT
echo "Grabando. Provoca los avisos en djay y luego presiona Ctrl+C."
RUST_LOG=s8_sysone_unknown=trace,s8_performer_full=trace,s8_sysone_all=trace S8_PERFORMER_DISPLAY=1 \
  ./target/release/s8-djay-bridge 2>&1 | tee avisos-bridge.txt
