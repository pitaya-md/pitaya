#!/usr/bin/env bash
# Opens the latest Mac build of a branch with a throwaway vault. Needs `gh`, signed in.
set -euo pipefail

usage="usage: scripts/try-mac.sh [--build] [--vault <folder>] [<branch>]"
workflow=mac-build.yml
branch=
vault=
build=false

fail() {
	echo "$1" >&2
	exit 1
}

while [ $# -gt 0 ]; do
	case $1 in
	--build) build=true ;;
	--vault)
		[ $# -gt 1 ] || fail "$usage"
		[ -d "$2" ] || fail "There is no folder $2"
		vault="$(cd "$2" && pwd)"
		shift
		;;
	-h | --help)
		echo "$usage"
		exit
		;;
	-*) fail "$usage" ;;
	*)
		[ -z "$branch" ] || fail "$usage"
		branch=$1
		;;
	esac
	shift
done

[ "$(uname -sm)" = "Darwin arm64" ] || fail "The build only runs on a Mac with Apple Silicon."
command -v gh >/dev/null || fail "Install the GitHub CLI: brew install gh"
gh auth status >/dev/null 2>&1 || fail "Sign in first: gh auth login"

cd "$(dirname "$0")/.."
[ -n "$branch" ] || branch="$(git branch --show-current)"
[ -n "$branch" ] || fail "No branch is checked out. Name one: $usage"
head="$(git ls-remote origin "refs/heads/$branch" | cut -f1)"
[ -n "$head" ] || fail "GitHub has no branch $branch. Push it first."

# The title of a run names the branch it built, which is not always the branch it ran on.
runs() {
	TITLE="Mac build of $branch" gh run list --workflow "$workflow" --limit 200 \
		--json databaseId,displayTitle,conclusion \
		--jq '.[] | select(.displayTitle == env.TITLE) | "\(.databaseId) \(.conclusion)"'
}

if $build; then
	before="$(runs | sort -rn | head -n 1 | cut -d' ' -f1)"
	gh workflow run "$workflow" -f branch="$branch"
	echo "Waiting for the build of $branch to start"
	run=
	for _ in $(seq 30); do
		sleep 4
		run="$(runs | sort -rn | head -n 1 | cut -d' ' -f1)"
		[ "$run" = "$before" ] || break
		run=
	done
	[ -n "$run" ] || fail "The build did not start. See: gh run list --workflow $workflow"
	gh run watch "$run" --exit-status --interval 15 || fail "The build failed. See: gh run view $run --log-failed"
else
	run="$(runs | awk '$2 == "success" { print $1 }' | sort -rn | head -n 1)"
	[ -n "$run" ] || fail "No build of $branch has passed. Make one: scripts/try-mac.sh --build $branch"
fi

folder="$(mktemp -d "${TMPDIR:-/tmp}/pitaya-try.XXXXXX")"
gh run download "$run" --dir "$folder/download" ||
	fail "Run $run has no app to download. Builds are kept for 3 days: scripts/try-mac.sh --build $branch"
archive="$(find "$folder/download" -name 'Pitaya-*.zip' | head -n 1)"
[ -n "$archive" ] || fail "Run $run has no Pitaya.app"
ditto -x -k "$archive" "$folder"
app="$folder/Pitaya.app"
codesign --verify --strict "$app" || fail "The signature of the app is broken: $app"

commit="$(/usr/libexec/PlistBuddy -c 'Print :PitayaCommit' "$app/Contents/Info.plist")"
echo "Branch  $branch"
echo "Commit  $commit"
gh api "repos/{owner}/{repo}/commits/$commit" --jq '.commit | "        \(.message | split("\n")[0]) (\(.author.date))"' || true
if [ "$commit" != "$head" ]; then
	echo "This build is not the latest commit of $branch, which is $head."
	echo "To build that one: scripts/try-mac.sh --build $branch"
fi

if [ -z "$vault" ]; then
	vault="$folder/Test vault"
	mkdir -p "$vault"
	printf '# Test vault\n\nThis vault is thrown away. Nothing here is real.\n\n- [ ] Try a task\n- [[Another note]]\n' \
		>"$vault/Welcome.md"
	printf '# Another note\n\nBack to [[Welcome]].\n' >"$vault/Another note.md"
fi
echo "Vault   $vault"
echo "App     $app"
open -n "$app" --args --data-dir "$folder/data" "$vault"
