#!/bin/sh
# A Condr Server and GUI apart from the ones in use, for trying a build by hand. Every
# command runs with HOME, TMPDIR and the XDG directories under one directory, without the
# CONDR_* a Pane passes down, so nothing reaches this machine's own Server.
#
#   script/isolated/isolated.sh start        start the Server, then the GUI
#   script/isolated/isolated.sh stop         close that GUI and stop that Server
#   script/isolated/isolated.sh <command>    run a command there, e.g. condr workspace list
#
# CONDR_ISOLATED is the directory (default /tmp/condr-isolated; delete it for a fresh
# Session), CONDR_ISOLATED_BIN where condr and condr-gui are (default target/debug).
set -eu

repo=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
# Under /tmp, not macOS's long TMPDIR: the socket's path must fit in 104 bytes.
dir=${CONDR_ISOLATED:-/tmp/condr-isolated}
bin=${CONDR_ISOLATED_BIN:-$repo/target/debug}

if [ "$#" -eq 0 ]; then
    sed -n '2,11s/^# \{0,1\}//p' "$0"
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
mkdir -p "$dir/tmp"
mkdir -m 700 -p "$dir/run"
# HOME and TMPDIR hold everything on macOS (the socket goes under TMPDIR); Linux follows
# the XDG directories when they are set.
export HOME="$dir" TMPDIR="$dir/tmp/" PATH="$bin:$PATH" \
    XDG_CONFIG_HOME="$dir/.config" XDG_DATA_HOME="$dir/.local/share" \
    XDG_STATE_HOME="$dir/.local/state" XDG_RUNTIME_DIR="$dir/run"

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
