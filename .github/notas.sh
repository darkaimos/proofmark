#!/usr/bin/env bash
# Notas de una versión: los commits desde la anterior. Una definitiva cuenta desde la última definitiva.
set -euo pipefail

etiqueta=$1
filtro=(--exclude "$etiqueta")
[[ $etiqueta == *-rc.* ]] || filtro+=(--exclude '*-rc.*')
desde=$(git describe --tags --abbrev=0 --match 'v*' "${filtro[@]}" HEAD 2>/dev/null || true)

echo "## Cambios"
echo
git log --reverse --format='- %s' ${desde:+"$desde.."}HEAD
cat <<'FIN'

## Descargar

Baja el ZIP de tu sistema, descomprímelo y abre `proofmark`. No hace falta instalar nada más.

- **Windows**: el programa no está firmado, así que puede salir un aviso azul. Pulsa «Más información» y
  «Ejecutar de todas formas».
- **macOS**: sin probar en un equipo real.
FIN
