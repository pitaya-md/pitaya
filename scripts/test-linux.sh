#!/usr/bin/env bash
# Runs the Rust tests on Linux without the ones in linux-known-failures.txt, which only pass on
# macOS. Runs several test programs at once and shows only what fails.
#
#   scripts/test-linux.sh                      the workspace
#   scripts/test-linux.sh -p vault [test]      a crate, or one test by its whole name
#   scripts/test-linux.sh --changed [base]     what this branch changed since its base, and the
#                                              crates that depend on it
set -euo pipefail
cd "$(dirname "$0")/.."

known_failures="$PWD/scripts/linux-known-failures.txt"

changed_packages() {
	local base files crate
	base=$(git merge-base "$1" HEAD)
	files=$({
		git diff --name-only "$base"
		git ls-files --others --exclude-standard
	} | grep -vE '^(apps|docs|\.github)/|\.md$' || true)
	if grep -qvE '^(crates/|$)' <<<"$files"; then
		echo --workspace
		return
	fi
	for crate in $(cut -d/ -f2 <<<"$files" | sort -u); do
		[ -d "crates/$crate" ] || continue
		cargo tree --workspace --invert "$crate" --edges normal,build,dev --prefix none --format '{p}'
	done | awk 'NF { print $1 }' | sort -u | sed 's/^/--package=/'
}

selection=()
filter=()
while [ $# -gt 0 ]; do
	case "$1" in
	--changed)
		base=origin/main
		if [ $# -gt 1 ]; then
			base=$2
			shift
		fi
		packages=$(changed_packages "$base")
		if [ -z "$packages" ]; then
			echo "No crate changed since $base" >&2
			exit 0
		fi
		mapfile -t selection <<<"$packages"
		;;
	-p | --package | --exclude | --test | --bin | --features | -j | --jobs)
		selection+=("$1" "$2")
		shift
		;;
	-*) selection+=("$1") ;;
	*) filter+=("$1") ;;
	esac
	shift
done
[ ${#selection[@]} -gt 0 ] || selection=(--workspace)

results=$(mktemp -d)
trap 'rm -rf "$results"' EXIT

cargo test --tests --no-run --message-format=json-render-diagnostics "${selection[@]}" |
	jq -r 'select(.executable and .profile.test) | [.manifest_path, .executable] | @tsv' \
		>"$results/all"
# The longest go first, so that none of them runs alone at the end.
longest='/(sync_engine|sync_ui|sharing_ui|collab_ui|diagram_ui)/'
{
	grep -E "$longest" "$results/all" || true
	grep -vE "$longest" "$results/all" || true
} >"$results/programs"

skips=()
while IFS= read -r name; do
	skips+=(--skip "$name")
done <"$known_failures"
echo "Leaving out $((${#skips[@]} / 2)) tests listed in $known_failures" >&2

# Root ignores file permissions, and some tests need a file that cannot be written.
as_user=()
if [ "$(id -u)" -eq 0 ]; then
	drop=-dac_override,-dac_read_search
	as_user=(setpriv --inh-caps="$drop" --bounding-set="$drop")
fi

run_program() {
	local manifest=$1 program=$2 log
	shift 2
	log="$RESULTS/$(basename "$program").log"
	cd "$(dirname "$manifest")"
	if ! CARGO_MANIFEST_DIR=$PWD "$program" "$@" >"$log" 2>&1; then
		mv "$log" "$log.failed"
	fi
}
export -f run_program
export RESULTS=$results

tr '\t\n' '\0\0' <"$results/programs" |
	"${as_user[@]}" xargs -0 -n 2 -P "$(nproc)" bash -c \
		'arguments=("${@:1:$#-2}"); run_program "${@: -2}" "${arguments[@]}"' _ \
		--exact "${skips[@]}" "${filter[@]}"

cat "$results"/*.log* | awk '/^test result:/ { passed += $4; failed += $6; ignored += $8 }
	END { print passed + 0 " passed, " failed + 0 " failed, " ignored + 0 " ignored" }'
if compgen -G "$results/*.failed" >/dev/null; then
	for log in "$results"/*.failed; do
		echo "== $(basename "$log" .log.failed)"
		grep -vE '^test .* \.\.\. (ok|ignored)' "$log"
	done
	exit 1
fi
