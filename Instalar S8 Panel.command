#!/bin/bash
# Compila e instala S8 Panel (doble clic).
"$(dirname "$0")/tools/s8-panel/make-app.sh"
echo
read -r -p "Listo. Presiona Enter para cerrar."
