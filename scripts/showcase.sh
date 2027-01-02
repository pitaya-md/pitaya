#!/usr/bin/env bash
# Shows the app by itself, for a recording, and measures it. Nothing of an installed Pitaya changes.
set -euo pipefail

usage="usage: scripts/showcase.sh [--app <Pitaya.app>] [--wait <seconds>] [--speed <times>]"
app=
options=()

fail() {
	echo "$1" >&2
	exit 1
}

while [ $# -gt 0 ]; do
	case $1 in
	--app | --wait | --speed)
		[ $# -gt 1 ] || fail "$usage"
		if [ "$1" = --app ]; then app=$2; else options+=("$1" "$2"); fi
		shift
		;;
	-h | --help)
		echo "$usage"
		exit
		;;
	*) fail "$usage" ;;
	esac
	shift
done

program="$("$(dirname "$0")/preview-app.sh" "$app")"
exec "$program" showcase ${options[@]+"${options[@]}"}
