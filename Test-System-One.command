#!/bin/zsh
set -eu
set -o pipefail
cd "${0:A:h}"
unset S8_DIRECT_BROWSE
unset S8_ROTARY_BROWSE
echo "S8-Slider-Test mapping: SYSTEM ONE row selection with rotary fallback."
export RUST_LOG=info,s8_browse=debug
bridge=./target/debug/s8-djay-bridge
if [[ ${1:-} == --check ]]; then
    exec "$bridge" --system-one-browse --check-browse-mode
fi
umask 077
log=$(mktemp "$PWD/target/system-one-browse.XXXXXXXX")
echo "Saving test log to $log"
"$bridge" --system-one-browse 2>&1 | tee "$log"
