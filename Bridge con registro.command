#!/bin/bash
# Abre el S8 bridge guardando el registro del navegador en browse-log.txt.
cd "$(dirname "$0")" || exit 1
pkill -f "target/release/s8-djay-bridge" 2>/dev/null
sleep 1
RUST_LOG=s8_browse=debug S8_PERFORMER_DISPLAY=1 ./target/release/s8-djay-bridge 2>&1 | tee browse-log.txt
