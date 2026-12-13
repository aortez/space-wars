#!/bin/sh
# Build the Garden training host binaries (`engine-client`, `spacewars-cli`,
# `engine-agent`) with the repo's pinned Rust toolchain into `target-189`.
#
# On x86_64 hosts with AVX2, enables `-C target-feature=+avx2` (deliberately
# without `+fma` or `target-cpu=native`) so 8-wide C3 inference vectorizes
# while preserving bit-exact IEEE-754 multiply/add rounding with portable
# x86-64 SSE2 builds. Pass `--portable` to omit `+avx2`.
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
            sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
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

if [ "$portable" -eq 0 ]; then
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
    RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C target-feature=+avx2"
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
