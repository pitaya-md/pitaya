# sh -c <this> pitaya-update <process> <command...>
process=$1
shift
rounds=0
while kill -0 "$process" 2>/dev/null; do
	rounds=$((rounds + 1))
	[ "$rounds" -le 600 ] || exit 1
	sleep 0.1
done
exec "$@"
