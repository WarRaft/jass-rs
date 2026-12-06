#!/bin/sh
# Downloads the declarations of the game's scripts (natives, functions,
# types, globals) and their descriptions from warraft.org (each one's
# post, GET /api/declarations/all) and writes them as Rust:
# src/declarations.rs, the base the editor and the fixes read with no
# network. Run it, then commit. SITE=http://127.0.0.1:3000 for a local one.
set -e
cd "$(dirname "$0")"
python3 -I tools/declarations.py "${SITE:-https://warraft.org}" src/declarations.rs
