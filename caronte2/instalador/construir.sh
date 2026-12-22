#!/bin/sh
# Compila CaronteSync y crea instalador/salida/CaronteSync-<versión>-instalador.exe
# Necesita, en Linux: cargo-xwin, clang, lld, nsis y 7z.
set -e
cd "$(dirname "$0")/.."
./compilar.sh
cd instalador
mkdir -p descargas salida
SIETE=2603
SUMA=edbee35370e14030e4c785cf88200f42dc651c1eb4217c1e3963c38a12f099b0
if ! echo "$SUMA  descargas/7za.exe" | sha256sum -c --quiet 2>/dev/null; then
    curl -fL -o descargas/7z.7z "https://www.7-zip.org/a/7z$SIETE-extra.7z"
    7z e -y -odescargas descargas/7z.7z x64/7za.exe License.txt >/dev/null
    mv descargas/License.txt descargas/7-Zip-licencia.txt
    echo "$SUMA  descargas/7za.exe" | sha256sum -c
fi
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml)
makensis -V2 "-DVERSION=$VERSION" caronte.nsi
ls -l salida
