#!/bin/sh
# A Condr Server and GUI apart from the ones in use, for trying a build by hand. Every
# command runs with Condr's directories under one directory, without the CONDR_* a Pane
# passes down, so nothing reaches this machine's own Server; HOME, the shell's profile,
# SSH hosts and the tools' own configuration stay the person's.
#
#   script/isolated/isolated.sh start        start the Server, then the GUI
#   script/isolated/isolated.sh stop         close that GUI and stop that Server
#   script/isolated/isolated.sh <command>    run a command there, e.g. condr workspace list
#
# CONDR_ISOLATED is the directory (default /tmp/condr-isolated; delete it for a fresh
# Session), CONDR_ISOLATED_BIN where condr and condr-gui are (default target/debug). Not
# apart, as they live in the real profile: Autostart and agent hooks.
set -eu

repo=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
# Under /tmp, not macOS's long TMPDIR: the socket's path must fit in 104 bytes.
dir=${CONDR_ISOLATED:-/tmp/condr-isolated}
bin=${CONDR_ISOLATED_BIN:-$repo/target/debug}

if [ "$#" -eq 0 ]; then
    sed -n '2,13s/^# \{0,1\}//p' "$0"
    exit 2
fi
for binary in condr condr-gui; do
    [ -x "$bin/$binary" ] || { echo "no $bin/$binary: run cargo build first" >&2; exit 1; }
done

# A Pane's CONDR_SOCKET_PATH, CONDR_PANE_ID or CONDR_BIN_PATH would lead back to the
# Server in use; the log filter is the one worth keeping.
for name in $(env | sed -n 's/^\(CONDR_[A-Za-z0-9_]*\)=.*/\1/p'); do
    [ "$name" = CONDR_LOG ] || unset "$name"
done
mkdir -m 700 -p "$dir/run"
# Only Condr's own directories move; the runtime one holds the socket and the GUI's
# single-instance lock.
export PATH="$bin:$PATH" CONDR_CONFIG_DIR="$dir/config" CONDR_DATA_DIR="$dir/data" \
    CONDR_STATE_DIR="$dir/state" CONDR_LOG_DIR="$dir/state" CONDR_RUNTIME_DIR="$dir/run"

case $1 in
start)
    condr server start
    nohup condr-gui >"$dir/gui.log" 2>&1 &
    echo $! >"$dir/gui.pid"
    echo "isolated Condr in $dir, the GUI's output in $dir/gui.log"
    ;;
stop)
    if [ -f "$dir/gui.pid" ]; then
        kill "$(cat "$dir/gui.pid")" 2>/dev/null || true
        rm -f "$dir/gui.pid"
    fi
    condr server stop
    ;;
*)
    exec "$@"
    ;;
esac
