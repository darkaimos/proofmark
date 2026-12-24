#!/usr/bin/env bash
# Decide qué versión toca publicar. Escribe «etiqueta=vX.Y.Z[-rc.N]», o «etiqueta=» si no toca ninguna.
set -euo pipefail

base=$(sed -n 's/^version = "\([0-9]*\.[0-9]*\.[0-9]*\).*"/\1/p' Cargo.toml | head -1)
while git rev-parse -q --verify "refs/tags/v$base" >/dev/null; do
  base="${base%.*}.$((${base##*.} + 1))"
done

case "$GITHUB_EVENT_NAME:$GITHUB_REF" in
  push:refs/tags/*)
    echo "etiqueta=${GITHUB_REF#refs/tags/}" ;;
  push:refs/heads/main)
    # Si el commit ya lleva una etiqueta, de publicarlo se encarga ella.
    if [ -n "$(git tag --points-at HEAD 'v*')" ]; then
      echo "etiqueta="
    else
      ultima=$(git tag --list "v$base-rc.*" | sed 's/.*-rc\.//' | sort -n | tail -1)
      echo "etiqueta=v$base-rc.$((${ultima:-0} + 1))"
    fi ;;
  workflow_dispatch:refs/heads/main)
    # Si el commit ya lleva una etiqueta definitiva, es esa la que falta por publicar.
    propia=$(git tag --points-at HEAD 'v*' | grep -v -- '-rc\.' | tail -1 || true)
    echo "etiqueta=${propia:-v$base}" ;;
  *)
    echo "etiqueta=" ;;
esac
