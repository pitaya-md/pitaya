#!/usr/bin/env bash
# Prints the program of a downloaded Pitaya.app, or builds the one of this repository.
set -euo pipefail

if [ -n "${1:-}" ]; then
	program="$1/Contents/MacOS/pitaya"
	[ -x "$program" ] || {
		echo "There is no Pitaya.app at $1" >&2
		exit 1
	}
	echo "$program"
	exit
fi

cd "$(dirname "$0")/.."
features=()
[ "$(uname -s)" = Darwin ] || features=(--features linux-windows)
cargo build --profile preview --locked -p pitaya --bin preview ${features[@]+"${features[@]}"} \
	--message-format json-render-diagnostics |
	sed -n 's/.*"name":"preview".*"executable":"\([^"]*\)".*/\1/p'
