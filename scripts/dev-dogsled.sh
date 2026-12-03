#!/usr/bin/env bash
# The development stack's own Dogsled publication: a private Herdr, the
# checkout's `dogsled serve` and `dogsled web`, and their readiness probes.
#
# Every path comes from the stack's environment (dev-stack.config.ts):
# DOGSLED_DEV_SERVE is `<checkout>/target/dev-serve/<stack>`, with the ledger
# in `state/` and the policy in `config.toml`. The processes run with an empty
# HOME and Herdr config there, a private Herdr socket, and an environment that
# holds nothing of the caller's: no Herdr pane, no SSH agent, no credentials.
# They never read or write the operator's Dogsled state or reach their Herdr.
#
# Modes:
#   up [process…]  Run `dev-stack up` without the caller's Herdr and SSH agent.
#   herdr          Prepare the private files, run `herdr server`, print a
#                  ready line once it answers on its socket, then reap the
#                  stack's processes and remove its private files when it
#                  stops.
#   serve | web    Run `dogsled serve` or `dogsled web`.
#   observed       Wait until `dogsled observation current` succeeds.
#   ready          Wait for the token, the gateway entrance and a published
#                  board on the loopback entrance.
#
# The waits are one-shot processes or log lines, not process-compose
# readiness probes (see process-compose.yaml). The reset at exit also runs
# when its supervisor has gone.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd -P)

die() {
	echo "dev-dogsled: $*" >&2
	exit 1
}

# `dev-stack up` for the whole stack. The stack's processes inherit this
# environment, so the caller's Herdr identity and SSH agent go first.
up() {
	local name
	for name in $(compgen -e); do
		case $name in
		HERDR_* | SSH_AUTH_SOCK | SSH_AGENT_PID | DOGSLED_STATE | DOGSLED_CONFIG) unset "$name" ;;
		esac
	done
	exec pnpm exec dev-stack up "$@"
}

# The stack's private paths, checked against the checkout before any use.
layout() {
	serve=${DOGSLED_DEV_SERVE:?DOGSLED_DEV_SERVE is unset: run this from moon run dev}
	local stack=${serve#"$root/target/dev-serve/"}
	if [[ $stack == "$serve" || ! $stack =~ ^[a-z0-9][a-z0-9-]*$ ]]; then
		die "DOGSLED_DEV_SERVE must be $root/target/dev-serve/<stack>, not $serve"
	fi
	[[ ${DOGSLED_STATE:-} == "$serve/state" ]] || die "DOGSLED_STATE must be $serve/state"
	[[ ${DOGSLED_CONFIG:-} == "$serve/config.toml" ]] || die "DOGSLED_CONFIG must be $serve/config.toml"
	: "${DOGSLED_DEV_WEB_PORT:?}" "${DOGSLED_GATEWAY_PORT:?}"
	# Unix socket paths hold at most 103 bytes on macOS. Dogsled puts its
	# observation sockets below XDG_RUNTIME_DIR when the state path is too
	# long; the longest is `dogsled/<32 hex>-producer.sock` (54 bytes with
	# the separator). A deep checkout gets a short private directory instead.
	runtime=$serve/run
	if ((${#runtime} + 54 > 103)); then
		local hash
		if command -v sha256sum >/dev/null; then
			hash=$(printf %s "$serve" | sha256sum)
		else
			hash=$(printf %s "$serve" | shasum -a 256)
		fi
		runtime=/tmp/dogsled-dev-${hash:0:12}
	fi
	socket=$runtime/herdr.sock
}

# A clean environment: the private HOME, Herdr socket, ledger and config,
# the private bin directory and the system tools. Nothing else is inherited.
private() {
	exec env -i \
		HOME="$serve/home" \
		USER="$(id -un)" \
		LOGNAME="$(id -un)" \
		SHELL=/bin/sh \
		TERM=dumb \
		LANG=en_US.UTF-8 \
		PATH="$serve/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
		TMPDIR="$serve/tmp" \
		XDG_CONFIG_HOME="$serve/home/.config" \
		XDG_DATA_HOME="$serve/home/.local/share" \
		XDG_STATE_HOME="$serve/home/.local/state" \
		XDG_CACHE_HOME="$serve/home/.cache" \
		XDG_RUNTIME_DIR="$runtime" \
		HERDR_SOCKET_PATH="$socket" \
		DOGSLED_STATE="$serve/state" \
		DOGSLED_CONFIG="$serve/config.toml" \
		"$@"
}

# The stack's processes: every one runs a binary from the private bin.
stack_pids() {
	pgrep -f -- "$serve/bin/" || true
}

# Stop what is left of the stack's processes: TERM, then KILL after 10 s.
reap() {
	local pids
	pids=$(stack_pids)
	[[ -z $pids ]] && return 0
	echo "dev-dogsled: stopping leftover stack processes: $pids" >&2
	# shellcheck disable=SC2086 # one PID per word
	kill -TERM $pids 2>/dev/null || true
	for _ in $(seq 1 100); do
		[[ -z $(stack_pids) ]] && return 0
		sleep 0.1
	done
	pids=$(stack_pids)
	# shellcheck disable=SC2086
	[[ -n $pids ]] && kill -KILL $pids 2>/dev/null || true
}

# Remove this stack's private files, and nothing else.
reset() {
	rm -rf -- "$serve"
	[[ $runtime == "$serve"/* ]] || rm -rf -- "$runtime"
}

directory() {
	mkdir -m 0700 "$1"
}

# Fresh private files: the ledger, the policy, HOME and the bin directory.
prepare() {
	# Resolve the host binaries before HOME changes. A version manager's shim
	# would need the caller's HOME, so take the executable it points at.
	local herdr dogsled=$root/target/debug/dogsled
	herdr=${DOGSLED_DEV_HERDR:-$(command -v herdr || true)}
	[[ -n $herdr ]] || die "herdr is not on PATH; set DOGSLED_DEV_HERDR to its executable"
	herdr=$(realpath "$herdr")
	[[ $(basename "$herdr") == herdr ]] || die "$herdr is not a herdr executable; set DOGSLED_DEV_HERDR"
	[[ -x $dogsled ]] || die "$dogsled is missing: moon run dev-dogsled builds it"

	reap
	reset
	mkdir -p "$root/target/dev-serve"
	directory "$serve"
	directory "$runtime"
	local sub
	for sub in state home tmp bin; do directory "$serve/$sub"; done
	[[ -O $runtime && ! -L $runtime ]] || die "$runtime is not a private directory of this user"
	ln -s "$herdr" "$serve/bin/herdr"
	ln -s "$dogsled" "$serve/bin/dogsled"
	(
		umask 077
		cat >"$serve/config.toml" <<-EOF
			# The development stack's Dogsled policy. dev-dogsled.sh writes it.
			[update]
			mode = "off"

			[web]
			port = $DOGSLED_DEV_WEB_PORT
			gateway_port = $DOGSLED_GATEWAY_PORT
		EOF
	)
	echo "dev-dogsled: $("$herdr" --version) at $herdr; socket $socket; state $serve/state"
}

stop_herdr() {
	[[ -n ${herdr_pid:-} ]] || return 0
	kill -TERM "$herdr_pid" 2>/dev/null || true
	wait "$herdr_pid" 2>/dev/null || true
}

# Runs once, at exit. A second signal, or a supervisor that has gone and
# left a broken pipe, must not stop the reset halfway.
cleanup() {
	trap '' HUP INT PIPE TERM
	# A failed write to a closed log must not end the reset either.
	set +e
	stop_herdr
	reap
	reset
}

herdr_server() {
	prepare
	trap cleanup EXIT
	trap 'exit 129' HUP
	trap 'exit 130' INT
	trap 'exit 141' PIPE
	trap 'exit 143' TERM
	# Not exec: the traps reap the stack and reset its files after Herdr stops.
	private "$serve/bin/herdr" server &
	herdr_pid=$!
	for _ in $(seq 1 300); do
		kill -0 "$herdr_pid" 2>/dev/null || die "herdr server stopped before it was ready"
		if [[ -S $socket ]] && (private "$serve/bin/herdr" status server --json >/dev/null 2>&1); then
			echo "dev-dogsled: private herdr ready on $socket"
			wait "$herdr_pid"
			return
		fi
		sleep 0.1
	done
	die "herdr server did not answer on $socket"
}

observed() {
	for _ in $(seq 1 120); do
		if (private "$serve/bin/dogsled" observation current >/dev/null 2>&1); then
			echo "dev-dogsled: dogsled observation current succeeds"
			return 0
		fi
		sleep 0.5
	done
	die "dogsled serve published no observation"
}

ready() {
	local token=$serve/state/web/token board gateway
	for _ in $(seq 1 120); do
		if [[ -r $token && -s $token ]]; then
			gateway=$(curl --noproxy '*' -s -o /dev/null -w '%{http_code}' \
				"http://127.0.0.1:$DOGSLED_GATEWAY_PORT/api/board" || true)
			# The token goes to curl on stdin, never on a command line.
			board=$(printf 'Authorization: Bearer %s\n' "$(<"$token")" |
				curl --noproxy '*' -s -o /dev/null -w '%{http_code}' -H @- \
					"http://127.0.0.1:$DOGSLED_DEV_WEB_PORT/api/board" || true)
			if [[ $gateway == 401 && $board == 200 ]]; then
				echo "dev-dogsled: board published; gateway 127.0.0.1:$DOGSLED_GATEWAY_PORT refuses no token (401)"
				return 0
			fi
		fi
		sleep 0.5
	done
	die "no published board: gateway ${gateway:-none}, loopback board ${board:-none}"
}

mode=${1:-}
[[ $# -gt 0 ]] && shift
case $mode in
up) up "$@" ;;
herdr)
	layout
	herdr_server
	;;
serve)
	layout
	private "$serve/bin/dogsled" serve
	;;
web)
	layout
	private "$serve/bin/dogsled" web
	;;
observed)
	layout
	observed
	;;
ready)
	layout
	ready
	;;
*) die "usage: dev-dogsled.sh up|herdr|serve|web|observed|ready" ;;
esac
