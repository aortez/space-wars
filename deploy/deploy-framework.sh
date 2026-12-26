#!/bin/sh
# Build Space Wars release binaries once with `deploy/build-garden.sh` and
# install them together on this workstation and on the headless remote
# trainer host (`framework`) so the local display client and remote trainer
# stay on the exact same build.
#
# Usage:
#   deploy/deploy-framework.sh [options]
#
# Options:
#   --no-build         Skip `deploy/build-garden.sh` and deploy existing binaries
#   --local-only       Install locally into LOCAL_BIN_DIR only (skip remote host)
#   --remote-only      Deploy engine-agent to TRAINER_HOST only (skip local install)
#   --restart-viewer   Restart a running local `--training-remote` viewer after install
#   --host HOST        Remote SSH host (default: $TRAINER_HOST or `framework`)
#   --remote ADDR      Default remote address for `spacewars-training` wrapper
#                      (default: $SPACEWARS_TRAINING_REMOTE or `<host>.local:7878`)
#   --portable|--avx2  Forwarded to `deploy/build-garden.sh`
#   -h, --help         Show this help text
#
# Environment overrides:
#   TRAINER_HOST       Remote SSH target (default: framework)
#   REMOTE_BIN_DIR     Remote install dir (default: /opt/space-wars/bin)
#   TRAINER_SERVICE    Remote systemd unit (default: spacewars-trainer.service)
#   LOCAL_BIN_DIR      Local install dir (default: $HOME/.local/bin)
#   KEEP_BACKUPS       Number of remote `.prev-*` backups to keep (default: 2)
set -eu

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)

do_build=1
do_local=1
do_remote=1
restart_viewer=0
build_flag=
trainer_host=${TRAINER_HOST:-framework}
remote_bin_dir=${REMOTE_BIN_DIR:-/opt/space-wars/bin}
trainer_service=${TRAINER_SERVICE:-spacewars-trainer.service}
local_bin_dir=${LOCAL_BIN_DIR:-$HOME/.local/bin}
keep_backups=${KEEP_BACKUPS:-2}
remote_addr=${SPACEWARS_TRAINING_REMOTE:-}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --no-build)
            do_build=0
            shift
            ;;
        --local-only)
            do_remote=0
            shift
            ;;
        --remote-only)
            do_local=0
            shift
            ;;
        --restart-viewer)
            restart_viewer=1
            shift
            ;;
        --host)
            [ "$#" -ge 2 ] || { echo "deploy-framework.sh: --host requires a value" >&2; exit 2; }
            trainer_host=$2
            shift 2
            ;;
        --remote)
            [ "$#" -ge 2 ] || { echo "deploy-framework.sh: --remote requires a value" >&2; exit 2; }
            remote_addr=$2
            shift 2
            ;;
        --portable|--avx2)
            build_flag=$1
            shift
            ;;
        -h|--help)
            sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            printf 'deploy-framework.sh: unknown option: %s\n' "$1" >&2
            exit 2
            ;;
    esac
done

if [ -z "$remote_addr" ]; then
    case "$trainer_host" in
        *.*) remote_addr="${trainer_host}:7878" ;;
        *)   remote_addr="${trainer_host}.local:7878" ;;
    esac
fi

target_dir="${CARGO_TARGET_DIR:-$repo_root/target-garden}"
release_dir="$target_dir/release"

if [ "$do_build" -eq 1 ]; then
    if [ -n "$build_flag" ]; then
        "$repo_root/deploy/build-garden.sh" "$build_flag"
    else
        "$repo_root/deploy/build-garden.sh"
    fi
fi

for bin in engine-client engine-agent spacewars-cli; do
    if [ ! -x "$release_dir/$bin" ]; then
        printf 'deploy-framework.sh: missing executable %s (run without --no-build)\n' \
            "$release_dir/$bin" >&2
        exit 1
    fi
done

build_sha=$(sha256sum "$release_dir/engine-agent" | awk '{print $1}')
printf 'Syncing Space Wars build (engine-agent sha256=%.12s)\n' "$build_sha"

if [ "$do_local" -eq 1 ]; then
    mkdir -p "$local_bin_dir"
    for bin in engine-client engine-agent spacewars-cli; do
        install -m 0755 "$release_dir/$bin" "$local_bin_dir/$bin.new"
        mv -f "$local_bin_dir/$bin.new" "$local_bin_dir/$bin"
    done
    wrapper_tmp="$local_bin_dir/spacewars-training.new"
    cat >"$wrapper_tmp" <<EOF
#!/bin/sh
set -eu
exec "$local_bin_dir/engine-client" --training-remote "\${SPACEWARS_TRAINING_REMOTE:-$remote_addr}" "\$@"
EOF
    chmod 0755 "$wrapper_tmp"
    mv -f "$wrapper_tmp" "$local_bin_dir/spacewars-training"
    icon_src="$repo_root/crates/engine-client/ui/icons/space-wars.png"
    if [ -r "$icon_src" ]; then
        icon_dir="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps"
        mkdir -p "$icon_dir"
        install -m 0644 "$icon_src" "$icon_dir/space-wars.png.new"
        mv -f "$icon_dir/space-wars.png.new" "$icon_dir/space-wars.png"
    fi
    printf 'Local: installed engine-client, engine-agent, spacewars-cli, spacewars-training -> %s\n' \
        "$local_bin_dir"
fi

if [ "$do_remote" -eq 1 ]; then
    stamp=$(date +%Y%m%d-%H%M%S)
    remote_tmp="/tmp/engine-agent.deploy.$$"
    scp -q "$release_dir/engine-agent" "${trainer_host}:${remote_tmp}"
    ssh "$trainer_host" \
        "REMOTE_BIN_DIR='$remote_bin_dir' TRAINER_SERVICE='$trainer_service' REMOTE_TMP='$remote_tmp' STAMP='$stamp' KEEP_BACKUPS='$keep_backups' sh -eu" <<'REMOTE_EOF'
sudo install -d -m 0755 "$REMOTE_BIN_DIR"
sudo systemctl stop "$TRAINER_SERVICE"
if [ -f "$REMOTE_BIN_DIR/engine-agent" ]; then
    sudo cp -a "$REMOTE_BIN_DIR/engine-agent" "$REMOTE_BIN_DIR/engine-agent.prev-$STAMP"
fi
sudo install -m 0755 -o root -g root "$REMOTE_TMP" "$REMOTE_BIN_DIR/engine-agent"
rm -f "$REMOTE_TMP"
old_backups=$(ls -1t "$REMOTE_BIN_DIR"/engine-agent.prev-* 2>/dev/null | tail -n +"$((KEEP_BACKUPS + 1))" || true)
if [ -n "$old_backups" ]; then
    printf '%s\n' "$old_backups" | xargs -r sudo rm -f --
fi
sudo systemctl start "$TRAINER_SERVICE"
sudo systemctl is-active --quiet "$TRAINER_SERVICE"
REMOTE_EOF
    remote_sha=$(ssh "$trainer_host" "sha256sum '$remote_bin_dir/engine-agent'" | awk '{print $1}')
    if [ "$remote_sha" != "$build_sha" ]; then
        printf 'deploy-framework.sh: sha256 mismatch on %s (local=%s remote=%s)\n' \
            "$trainer_host" "$build_sha" "$remote_sha" >&2
        exit 1
    fi
    printf 'Remote (%s): deployed engine-agent (sha256=%.12s) and restarted %s\n' \
        "$trainer_host" "$remote_sha" "$trainer_service"
fi

if [ "$restart_viewer" -eq 1 ] && [ "$do_local" -eq 1 ]; then
    if pgrep -f "engine-client.*--training-remote" >/dev/null 2>&1; then
        pkill -f "engine-client.*--training-remote" || true
        sleep 0.5
        nohup "$local_bin_dir/spacewars-training" >/dev/null 2>&1 &
        printf 'Local: restarted spacewars-training viewer against %s\n' "$remote_addr"
    else
        printf 'Local: no running --training-remote viewer found (start with `spacewars-training`)\n'
    fi
fi
