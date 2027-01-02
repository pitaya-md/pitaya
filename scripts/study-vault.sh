#!/usr/bin/env bash
# Writes a vault of mathematics and history notes, and opens it in an app with its own data folder.
set -euo pipefail

usage="usage: scripts/study-vault.sh [--app <Pitaya.app>] [<new folder>]"
app=
folder=

fail() {
	echo "$1" >&2
	exit 1
}

while [ $# -gt 0 ]; do
	case $1 in
	--app)
		[ $# -gt 1 ] || fail "$usage"
		app=$2
		shift
		;;
	-h | --help)
		echo "$usage"
		exit
		;;
	-*) fail "$usage" ;;
	*)
		[ -z "$folder" ] || fail "$usage"
		folder=$1
		;;
	esac
	shift
done

data="$(mktemp -d "${TMPDIR:-/tmp}/pitaya-studies.XXXXXX")"
[ -n "$folder" ] || folder="$data/Studies"
program="$("$(dirname "$0")/preview-app.sh" "$app")"

"$program" write-study-vault "$folder"
echo "Vault   $folder"
exec "$program" --data-dir "$data/data" "$folder"
