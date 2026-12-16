#!/usr/bin/env bash
# Pull a trained C3 creature brain from a remote training host (default: framework)
# as a zstd-compressed, SHA-256-verified `.json.zst` entry.
#
# By default writes into the repo fixture directory:
#   crates/engine-agent/fixtures/creature-brains/<slug>.json.zst
# Pass `--local` to install into the local user brain library instead:
#   ~/.config/spacewars/training/creature-brains/<slug>.json.zst
#
# Usage:
#   deploy/pull-brain.sh --name "Clock Duck v16" [options]
#
# Options:
#   --name <NAME>       Human-friendly brain name (derives `<slug>.json.zst`). Required.
#   --run <RUN>         Run directory name under live root or archive, or absolute path
#                       on the training host. Defaults to the latest live run.
#   --genome <ID>       Specific genome ID/prefix inside the run (defaults to champion).
#   --notes <TEXT>      Optional provenance notes stored in the signed envelope.
#   --host <HOST>       SSH host running the trainer [default: framework].
#   --local             Save to local creature-brains library instead of the repo fixture dir.
#   --out <PATH>        Explicit output file path (must end in `<slug>.json` or `<slug>.json.zst`).
#   --overwrite         Overwrite an existing target file.
set -euo pipefail

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
host=framework
name=
run_spec=
genome=
notes=
local_mode=0
out_path=
overwrite=0

usage() {
    sed -n '2,23p' "$0" | sed 's/^# \{0,1\}//'
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --name) name=$2; shift 2 ;;
        --run) run_spec=$2; shift 2 ;;
        --genome) genome=$2; shift 2 ;;
        --notes) notes=$2; shift 2 ;;
        --host) host=$2; shift 2 ;;
        --local) local_mode=1; shift ;;
        --out) out_path=$2; shift 2 ;;
        --overwrite) overwrite=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) printf 'Unknown argument: %s\n' "$1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ -z "$name" ]; then
    printf 'deploy/pull-brain.sh: --name is required.\n' >&2
    usage >&2
    exit 2
fi

slug=$(printf '%s' "$name" | tr '[:upper:]' '[:lower:]' | sed -E 's/[^a-z0-9_]+/-/g; s/^-+//; s/-+$//' | cut -c1-64)
if [ -z "$slug" ]; then
    printf 'deploy/pull-brain.sh: --name must contain at least one ASCII letter or digit.\n' >&2
    exit 2
fi

if [ -z "$out_path" ]; then
    if [ "$local_mode" -eq 1 ]; then
        cfg_root="${SPACEWARS_CONFIG_DIR:-${XDG_CONFIG_HOME:-$HOME/.config}/spacewars}"
        out_path="$cfg_root/training/creature-brains/${slug}.json.zst"
    else
        out_path="$repo_root/crates/engine-agent/fixtures/creature-brains/${slug}.json.zst"
    fi
fi

if [ "$overwrite" -eq 0 ] && [ -e "$out_path" ]; then
    printf 'deploy/pull-brain.sh: %s already exists (pass --overwrite to replace).\n' "$out_path" >&2
    exit 1
fi

remote_run=$(ssh "$host" bash -s -- "$run_spec" <<'EOF'
set -euo pipefail
spec=$1
live_root=/var/lib/spacewars-trainer/duck-clock
archive_root=/var/lib/spacewars-trainer/archive
if [ -z "$spec" ]; then
    latest=$(ls -1dt "$live_root"/run-* 2>/dev/null | head -n 1 || true)
    if [ -z "$latest" ]; then
        echo "no live runs found under $live_root" >&2
        exit 1
    fi
    printf '%s\n' "$latest"
elif [ -d "$spec" ]; then
    printf '%s\n' "$spec"
elif [ -d "$live_root/$spec" ]; then
    printf '%s\n' "$live_root/$spec"
elif [ -d "$archive_root/$spec" ]; then
    printf '%s\n' "$archive_root/$spec"
else
    echo "run '$spec' not found under $live_root or $archive_root" >&2
    exit 1
fi
EOF
)

mkdir -p "$(dirname "$out_path")"
tmp=$(mktemp "${out_path}.tmp.XXXXXX")
trap 'rm -f "$tmp"' EXIT

compress_flag=()
case "$out_path" in
    *.json.zst) compress_flag=(--compress) ;;
    *.json) ;;
    *)
        printf 'deploy/pull-brain.sh: output path must end in .json or .json.zst (%s)\n' "$out_path" >&2
        exit 2
        ;;
esac

remote_args=(/opt/space-wars/bin/engine-agent brain promote "$remote_run" --name "$name" --out -)
if [ "${#compress_flag[@]}" -gt 0 ]; then
    remote_args+=("${compress_flag[@]}")
fi
if [ -n "$genome" ]; then
    remote_args+=(--genome "$genome")
fi
if [ -n "$notes" ]; then
    remote_args+=(--notes "$notes")
fi

# Quote remote args safely via printf %q before passing over ssh.
quoted_cmd=$(printf '%q ' "${remote_args[@]}")
ssh "$host" "$quoted_cmd" > "$tmp"

if [ ! -s "$tmp" ]; then
    printf 'deploy/pull-brain.sh: received empty output from %s\n' "$host" >&2
    exit 1
fi

mv "$tmp" "$out_path"
trap - EXIT

size_bytes=$(wc -c < "$out_path")
printf 'Pulled %s from %s:%s (%s bytes)\n' "$out_path" "$host" "$remote_run" "$size_bytes"
if command -v zstdcat >/dev/null 2>&1 && [[ "$out_path" == *.json.zst ]]; then
    zstdcat "$out_path" | python3 -c 'import json, sys; e = json.load(sys.stdin)["entry"]; print("  slug:", e["slug"], "| task:", e["origin"]["task"], "| gen:", e["origin"].get("generation"), "| recipe:", e["origin"].get("recipe"), "| genome:", e["genome_id"][:12])'
fi
