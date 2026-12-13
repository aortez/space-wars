#!/bin/sh
# Build the Garden training host binaries (`engine-client`, `spacewars-cli`,
# `engine-agent`) with the repo's pinned Rust toolchain into `target-189`.
#
# On x86_64 hosts with AVX2, enables `-C target-feature=+avx2` (deliberately
# without `+fma` or `target-cpu=native`) so 8-wide C3 inference vectorizes
# while preserving bit-exact IEEE-754 rounding with SSE2 and AArch64 NEON.
#
# Usage:
#   deploy/build-garden.sh [--portable] [extra cargo build args...]
set -eu

portable=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        --portable)
            portable=1
            shift
            ;;
        -h|--help)
            sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        --)
            shift
            break
            ;;
        *)
            break
            ;;
    esac
done

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$repo_root"

if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
    PATH="$HOME/.cargo/bin:$PATH"
    export PATH
fi

toolchain=${SPACEWARS_TOOLCHAIN:-}
if [ -z "$toolchain" ] && [ -r rust-toolchain.toml ]; then
    toolchain=$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' rust-toolchain.toml | head -n 1)
fi
toolchain=${toolchain:-1.89.0}

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo_root/target-189}"

if [ "$portable" -eq 0 ] \
    && [ "$(uname -m)" = x86_64 ] \
    && [ -r /proc/cpuinfo ] \
    && grep -qw avx2 /proc/cpuinfo
then
    case " ${RUSTFLAGS:-} " in
        *target-feature*|*target-cpu*) ;;
        *)
            RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C target-feature=+avx2"
            export RUSTFLAGS
            ;;
    esac
fi

printf 'Garden build: toolchain=+%s target_dir=%s rustflags=%s\n' \
    "$toolchain" "$CARGO_TARGET_DIR" "${RUSTFLAGS:-<default>}" >&2

exec cargo "+$toolchain" build --locked --release \
    -p engine-client -p spacewars-cli -p engine-agent \
    "$@"
