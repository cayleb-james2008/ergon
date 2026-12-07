#!/usr/bin/env bash
# Optional add-on: lets Ergon read scanned PDFs and photos of pages.
# Downloads about 4 GB; reading uses about 8 GB of memory and no graphics card,
# roughly half a minute a page. Linux x86_64.
# Usage: scripts/install-ocr.sh [DATA_DIR]   (the folder Ergon runs with; default: data)
# On a server: docker compose --env-file ergon.conf exec ergon ergon-install-ocr /data
set -euo pipefail
[ "$(uname -sm)" = "Linux x86_64" ] || { echo "This add-on is only built for Linux x86_64." >&2; exit 1; }
command -v pdftoppm >/dev/null || { echo "Install poppler-utils first (it provides pdftoppm)." >&2; exit 1; }
dir="${ERGON_OCR_DIR:-${1:-${ERGON_DATA_DIR:-data}}/ocr}"
mkdir -p "$dir"

# Everything is pinned to an exact version and checked before it is used.
get() { # file url sha256
  if ! echo "$3  $dir/$1" | sha256sum -c --status 2>/dev/null; then
    curl -fL --retry 3 -o "$dir/$1.part" "$2"
    echo "$3  $dir/$1.part" | sha256sum -c --status || { echo "$1: download does not match its checksum" >&2; exit 1; }
    mv "$dir/$1.part" "$dir/$1"
  fi
}
# llama.cpp conversion of baidu/Unlimited-OCR (MIT) by its llama.cpp contributor.
# Smaller quantizations (Q4) lost whole tables in testing, so this one is Q8.
hf=https://huggingface.co/sabafallah/Unlimited-OCR-GGUF/resolve/af78953c7c3a754b23e3a4675c9a0eee32e8469f
get llama.tar.gz https://github.com/ggml-org/llama.cpp/releases/download/b10400/llama-b10400-bin-ubuntu-x64.tar.gz ce3aadaadcc443f46d0d9eaa5c688d4370e25b90bd7e6e903cabcaa72dd2a584
get model.gguf "$hf/unlimited-ocr-q8_0.gguf" dc7848fcd03807dfd382462a58a8ea3659b2e4426f92ef9b7d8e2205153da29f
get mmproj.gguf "$hf/mmproj-unlimited-ocr-bf16.gguf" 2bd6b27e24f76bce79099c21c4985bf3d69dc18accbf58ca055d4147ef6c3cd2
mkdir -p "$dir/llama"
tar xzf "$dir/llama.tar.gz" -C "$dir/llama" --strip-components=1
echo "Document reading is installed in $dir. To remove it, delete that folder."
