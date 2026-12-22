#!/bin/sh
# Compila para Windows de 64 bits desde Linux. Necesita: cargo install cargo-xwin, clang, lld.
# Uso: ./compilar.sh [opciones de cargo]     Resultado: target/x86_64-pc-windows-msvc/release
set -e
cd "$(dirname "$0")"
# El programa no necesita el paquete de Visual C++ en el servidor.
export RUSTFLAGS="-C target-feature=+crt-static"
exec cargo xwin build --release --target x86_64-pc-windows-msvc "$@"
