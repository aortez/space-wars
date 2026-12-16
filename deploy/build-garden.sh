#!/bin/sh
# Build the Garden training host binaries (`engine-client`, `spacewars-cli`,
# `engine-agent`) with the repo's pinned Rust toolchain into `target-garden`.
#
# On x86_64 hosts with AVX-512 (F/VL/DQ/BW + AVX2 + POPCNT, e.g. Zen 5),
# enables `-C target-feature=+avx2,+popcnt,+avx512f,+avx512vl,+avx512dq,+avx512bw`;
# on AVX2-only hosts (e.g. Garden's Zen 2), enables `+avx2` (plus `+popcnt`
# when present). Deliberately omits `+fma` and `target-cpu=native` so 16-wide
# C3 inference vectorizes while preserving bit-exact IEEE-754 multiply/add
# rounding with portable x86-64 SSE2 builds. Pass `--avx2` to cap at AVX2 on
# an AVX-512 host, or `--portable` to omit all extra target features.
#
# Usage:
#   deploy/build-garden.sh [--portable|--avx2] [extra cargo build args...]
set -eu

mode=auto
while [ "$#" -gt 0 ]; do
    case "$1" in
        --portable)
            mode=portable
            shift
            ;;
        --avx2)
            mode=avx2
            shift
            ;;
        -h|--help)
            sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'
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

if [ "${CARGO_ENCODED_RUSTFLAGS+set}" = set ]; then
    printf 'deploy/build-garden.sh: CARGO_ENCODED_RUSTFLAGS is set (overrides RUSTFLAGS); unset it or invoke cargo directly.\n' >&2
    exit 2
fi

case " ${RUSTFLAGS:-} " in
    *target-feature*|*target_feature*|*target-cpu*|*target_cpu*)
        printf 'deploy/build-garden.sh: inherited RUSTFLAGS sets target-cpu/target-feature (%s); unset RUSTFLAGS or invoke cargo directly.\n' "$RUSTFLAGS" >&2
        exit 2
        ;;
esac

if [ "$mode" != portable ]; then
    if [ -n "${CARGO_BUILD_TARGET:-}" ]; then
        printf 'deploy/build-garden.sh: pass --portable when cross-compiling with CARGO_BUILD_TARGET (%s).\n' "$CARGO_BUILD_TARGET" >&2
        exit 2
    fi
    for arg in "$@"; do
        case "$arg" in
            --target|--target=*)
                printf 'deploy/build-garden.sh: pass --portable when cross-compiling with --target.\n' >&2
                exit 2
                ;;
        esac
    done
fi

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$repo_root"

if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
    PATH="$HOME/.cargo/bin:$PATH"
    export PATH
fi

toolchain=${SPACEWARS_TOOLCHAIN:-}
if [ -z "$toolchain" ] && [ -r rust-toolchain.toml ]; then
    toolchain=$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' rust-toolchain.toml | head -n 1)
fi
toolchain=${toolchain:-1.100.1}

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo_root/target-garden}"

cpu_has() {
    [ -r /proc/cpuinfo ] && grep -qw -- "$1" /proc/cpuinfo
}

features=
if [ "$mode" != portable ] && [ "$(uname -m)" = x86_64 ]; then
    if [ "$mode" = auto ] \
        && cpu_has avx2 \
        && cpu_has popcnt \
        && cpu_has avx512f \
        && cpu_has avx512vl \
        && cpu_has avx512dq \
        && cpu_has avx512bw
    then
        features="+avx2,+popcnt,+avx512f,+avx512vl,+avx512dq,+avx512bw"
    elif cpu_has avx2; then
        features="+avx2"
        if cpu_has popcnt; then
            features="$features,+popcnt"
        fi
    fi
fi

if [ -n "$features" ]; then
    RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C target-feature=$features"
else
    # Export even when empty so Cargo does not silently apply inherited
    # `CARGO_TARGET_<TRIPLE>_RUSTFLAGS` overrides on `--portable` builds.
    RUSTFLAGS="${RUSTFLAGS:-}"
fi
export RUSTFLAGS

printf 'Garden build: toolchain=+%s target_dir=%s rustflags=%s\n' \
    "$toolchain" "$CARGO_TARGET_DIR" "${RUSTFLAGS:-<default>}" >&2

exec cargo "+$toolchain" build --locked --release \
    -p engine-client -p spacewars-cli -p engine-agent \
    "$@"
