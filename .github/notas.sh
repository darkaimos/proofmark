#!/usr/bin/env bash
# Notas de una versión: los commits desde la anterior. Una definitiva cuenta desde la última definitiva.
set -euo pipefail

etiqueta=$1
filtro=(--exclude "$etiqueta")
[[ $etiqueta == *-rc.* ]] || filtro+=(--exclude '*-rc.*')
desde=$(git describe --tags --abbrev=0 --match 'v*' "${filtro[@]}" HEAD 2>/dev/null || true)

echo "## Changes"
echo
git log --reverse --format='- %s' ${desde:+"$desde.."}HEAD
cat <<'FIN'

## Download

Get the ZIP for your system, unzip it and open `proofmark`. There is nothing to install.

On Windows, the program isn't signed yet, so a blue warning may appear: choose “More info”, then “Run anyway”.
FIN
