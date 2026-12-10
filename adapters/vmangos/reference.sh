#!/usr/bin/env bash
set -euo pipefail
adapter=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd -- "$adapter/../.." && pwd)
# REFERENCE_INSTANCE picks one of several Reference Servers; instance 1 is the original one. Every
# instance shares instance 1's archives, binaries, imports and client extracts, and has its own
# runtime directory (database, config, credentials, logs, recordings), ports and compose project.
# Instance 1 keeps a caller's COMPOSE_PROJECT_NAME (the Conformance audit sets its own), else
# compose.yml's name.
instance=${REFERENCE_INSTANCE:-1}
[[ $instance =~ ^[1-9]$ ]] || { echo "REFERENCE_INSTANCE must be 1 through 9" >&2; exit 2; }
export REFERENCE_SHARED="$HOME/.cache/lyracore-scratch/reference-server"
export REFERENCE_ROOT=$REFERENCE_SHARED
if [[ $instance != 1 ]]; then
  REFERENCE_ROOT=$REFERENCE_SHARED/instances/$instance
  export COMPOSE_PROJECT_NAME=lyracore-reference-$instance
fi
export REFERENCE_LOGON_PORT=$((13724 + 10 * (instance - 1)))
export REFERENCE_WORLD_PORT=$((18085 + 10 * (instance - 1)))
REFERENCE_UID=$(id -u)
REFERENCE_GID=$(id -g)
export REFERENCE_UID REFERENCE_GID
export WIRE_CRASH_DIR="$REFERENCE_ROOT/diagnostics"
case ${1:-} in
  up|down|ps|logs)
    exec docker compose -f "$adapter/compose.yml" "$@"
    ;;
  setup)
    exec python3 "$adapter/setup.py" "${@:2}"
    ;;
  record)
    [[ $# == 2 || $# == 3 ]] || { echo "usage: reference.sh record OUTPUT [SCENARIO]" >&2; exit 2; }
    wire_bin=${WIRE_BIN:-$repo/target/debug/vanilla-wire}
    [[ -x $wire_bin ]] || { echo "build vanilla-wire or set WIRE_BIN" >&2; exit 2; }
    export WIRE_GM_ACCOUNT=CONFORMANCEGM WIRE_GM_CHARACTER=Conformsetup
    scenario=${3:-$repo/scenarios/connection_identity.toml}
    count=$(python3 - "$scenario" <<'PY'
import sys
import tomllib
with open(sys.argv[1], 'rb') as source:
    scenario = tomllib.load(source)
rolls = scenario.get('rolls', scenario.get('spell_rolls'))
if rolls is not None:
    print(rolls['reference_characters'])
elif scenario.get('schema_version') == 4:
    print(len(scenario.get('characters', [])))
else:
    print(1)
PY
    ) || exit 2
    passwords=("$REFERENCE_ROOT/credentials/player-password")
    peers=()
    for ((peer=2; peer<=count; peer++)); do
      passwords+=("$REFERENCE_ROOT/credentials/peer${peer}-password")
      peers+=("CONFORMANCE${peer}")
    done
    passwords+=("$REFERENCE_ROOT/credentials/gm-password")
    peer_accounts=$(IFS=,; echo "${peers[*]-}")
    cat "${passwords[@]}" |
      env WIRE_ADAPTER=vmangos WIRE_PEER_ACCOUNTS="$peer_accounts" "$wire_bin" record "$scenario" \
      "$REFERENCE_ROOT/provenance.json" "$2" \
      --host 127.0.0.1 --logon-port "$REFERENCE_LOGON_PORT" --world-port "$REFERENCE_WORLD_PORT" \
      --account CONFORMANCE --password-stdin
    ;;
  record-checked)
    [[ $# -ge 3 && $(($# % 2)) == 1 ]] || {
      echo "usage: reference.sh record-checked SCENARIO OUTPUT [SCENARIO OUTPUT ...]" >&2
      exit 2
    }
    shift
    scenarios=()
    outputs=()
    while [[ $# -gt 0 ]]; do
      [[ -f $1 && ! -e $2 && -d $(dirname -- "$2") ]] || {
        echo "scenario and output directory must exist; output file must be new: $1 $2" >&2
        exit 2
      }
      for output in ${outputs[@]+"${outputs[@]}"}; do
        [[ $output != "$2" ]] || { echo "each pair needs its own output: $2" >&2; exit 2; }
      done
      scenarios+=("$1")
      outputs+=("$2")
      shift 2
    done
    [[ -f $REFERENCE_ROOT/provenance.json ]] || { echo "Reference Server is not provisioned; run setup.py" >&2; exit 2; }
    exec 9> "$REFERENCE_ROOT/.audit.lock"
    if ! python3 - <<'PY'
import fcntl
try:
    fcntl.flock(9, fcntl.LOCK_EX | fcntl.LOCK_NB)
except BlockingIOError:
    raise SystemExit(1)
PY
    then
      echo "[reference] Reference Server is in use; another recording or audit holds the lock" >&2
      exit 3
    fi
    wire_bin=${WIRE_BIN:-$repo/target/debug/vanilla-wire}
    [[ -x $wire_bin ]] || { echo "build vanilla-wire or set WIRE_BIN" >&2; exit 2; }
    casts=()
    for scenario in "${scenarios[@]}"; do
      cast=$(python3 - "$scenario" <<'PY'
import sys
import tomllib
with open(sys.argv[1], 'rb') as source:
    scenario = tomllib.load(source)
if 'rolls' in scenario or 'spell_rolls' in scenario:
    names = ['Rollalpha','Rollbeta','Rollgamma','Rolldelta','Rollepsilon','Rollzeta','Rolleta','Rolltheta','Rolliota','Rollkappa','Rolambda','Rollmu','Rollnu','Rollxi','Rollomicron','Rollpi']
    for index, name in enumerate(names, 1):
        account = 'CONFORMANCE' if index == 1 else f'CONFORMANCE{index}'
        password = 'player' if index == 1 else f'peer{index}'
        print(f'{account}\t{name}\t{password}')
elif scenario.get('schema_version') == 4:
    for index, character in enumerate(scenario['characters'], 1):
        fixture = character['fixtures'][0]
        if fixture.get('verb') != 'character':
            raise SystemExit('named Character must start with a Character fixture')
        account = 'CONFORMANCE' if index == 1 else f'CONFORMANCE{index}'
        password = 'player' if index == 1 else f'peer{index}'
        print(f"{account}\t{fixture['name']}\t{password}")
else:
    fixtures = scenario.get('fixtures', [])
    if not fixtures or fixtures[0].get('verb') != 'character':
        raise SystemExit('first fixture must be a Character')
    print(f"CONFORMANCE\t{fixtures[0]['name']}\tplayer")
PY
      ) || exit 2
      casts+=("$cast")
    done
    mkdir -p "$REFERENCE_ROOT/recordings"
    scratch=$(mktemp -d "$REFERENCE_ROOT/recordings/checked.XXXXXXXX")
    started=0
    written=0
    output=
    results=()
    for scenario in "${scenarios[@]}"; do results+=(FAIL); done
    discard_pair() {
      if [[ $written == 1 ]]; then
        reset_characters || echo "[reference] could not remove all fixture Characters" >&2
        written=0
      fi
      rm -f -- "$output"
      output=
    }
    finish() {
      status=$?
      trap - EXIT
      if [[ -n $output ]]; then discard_pair; fi
      if [[ $started == 1 ]]; then
        echo "[reference] stopping Reference Server started by this command" >&2
        if ! "$adapter/reference.sh" down; then
          echo "[reference] stop failed; run reference.sh down" >&2
          [[ $status != 0 ]] || status=1
        fi
      fi
      if [[ ${#outputs[@]} == 1 ]]; then
        if [[ $status != 0 ]]; then rm -f -- "${outputs[0]}"; fi
      else
        for index in "${!scenarios[@]}"; do
          echo "[reference] ${results[index]} ${scenarios[index]}" >&2
        done
      fi
      rm -rf -- "$scratch"
      exit "$status"
    }
    reset_character() {
      local account=$1 character=$2 password=$3
      local proof_attempt=1 startup_attempt=0
      while true; do
        if "$wire_bin" scenario char-delete --host 127.0.0.1 --logon-port "$REFERENCE_LOGON_PORT" \
            --world-port "$REFERENCE_WORLD_PORT" --account "$account" --character "$character" \
            --password-stdin < "$REFERENCE_ROOT/credentials/${password}-password" \
            > "$scratch/reset.log" 2>&1; then
          return 0
        fi
        if [[ $proof_attempt -lt 3 ]] && grep -Eq 'logon proof rejected|server proof mismatch' "$scratch/reset.log"; then
          echo "[reference] SRP proof failed during fixture reset on handshake $proof_attempt/3; retrying" >&2
          ((proof_attempt+=1))
          continue
        fi
        if [[ ${4:-0} == 1 && $startup_attempt -lt 30 ]] && \
            grep -Eq 'failed to fill whole buffer|Connection refused|timed out' "$scratch/reset.log"; then
          ((startup_attempt+=1))
          echo "[reference] waiting for Reference Server login ($startup_attempt/30)" >&2
          sleep 1
          continue
        fi
        cat "$scratch/reset.log" >&2
        return 1
      done
    }
    reset_characters() {
      local startup=${1:-0} account character password failed=0
      for entry in "${character_accounts[@]}"; do
        IFS=$'\t' read -r account character password <<< "$entry"
        reset_character "$account" "$character" "$password" "$startup" || failed=1
      done
      return "$failed"
    }
    record_pair() {
      if [[ ${#character_accounts[@]} -gt 1 ]]; then
        python3 "$adapter/setup.py" --ensure-peers "$((${#character_accounts[@]} - 1))" || return 1
      fi
      reset_characters 1 || return 1
      written=1
      echo "[reference] recording first sample" >&2
      "$adapter/reference.sh" record "$output" "$scenario" || return 1
      reset_characters || return 1
      if python3 - "$scenario" <<'PYROLL'
import sys, tomllib
with open(sys.argv[1], 'rb') as source:
    scenario = tomllib.load(source)
    raise SystemExit(0 if 'rolls' in scenario or 'spell_rolls' in scenario else 1)
PYROLL
      then
        echo "[reference] single diagnostic roll check written to $output" >&2
        written=0
        return 0
      fi
      echo "[reference] recording repeat sample" >&2
      rm -f -- "$scratch/repeat.json"
      "$adapter/reference.sh" record "$scratch/repeat.json" "$scenario" || return 1
      echo "[reference] comparing repeat with first sample" >&2
      "$wire_bin" compare "$scenario" "$output" "$scratch/repeat.json" > "$scratch/comparison.json" || {
        cat "$scratch/comparison.json" >&2
        echo "[reference] repeat differs under scenario Equivalence Rules" >&2
        return 1
      }
      echo "[reference] repeat matches; Golden Trace written to $output" >&2
      reset_characters || return 1
      written=0
    }
    trap finish EXIT
    trap 'exit 129' HUP
    trap 'exit 130' INT
    trap 'exit 143' TERM
    running=$("$adapter/reference.sh" ps --status running --services) || exit 1
    if [[ -z $running ]]; then
      if ! python3 - <<'PYPORT'
import os
import socket
for port in (os.environ['REFERENCE_LOGON_PORT'], os.environ['REFERENCE_WORLD_PORT']):
    with socket.socket() as listener:
        try:
            listener.bind(('127.0.0.1', int(port)))
        except OSError:
            raise SystemExit(1)
PYPORT
      then
        echo "[reference] Reference Server ports are in use; wait and retry" >&2
        exit 3
      fi
      echo "[reference] starting provisioned Reference Server" >&2
      started=1
      "$adapter/reference.sh" up -d --wait --wait-timeout 180 || exit 1
    elif [[ $(printf '%s\n' "$running" | sort) != $(printf 'auth\ndatabase\nworld\n' | sort) ]]; then
      echo "[reference] partial Reference Server is running; inspect reference.sh ps" >&2
      exit 1
    else
      echo "[reference] reusing running Reference Server" >&2
    fi
    for attempt in $(seq 1 120); do
      if (echo > "/dev/tcp/127.0.0.1/$REFERENCE_LOGON_PORT") 2>/dev/null && \
          (echo > "/dev/tcp/127.0.0.1/$REFERENCE_WORLD_PORT") 2>/dev/null; then break; fi
      if [[ $attempt == 120 ]]; then echo "[reference] server ports did not open; inspect reference.sh logs" >&2; exit 1; fi
      sleep 1
    done
    failed=0
    for index in "${!scenarios[@]}"; do
      scenario=${scenarios[index]}
      output=${outputs[index]}
      character_accounts=()
      while IFS= read -r entry; do
        if [[ -n $entry ]]; then character_accounts+=("$entry"); fi
      done <<< "${casts[index]}"
      if record_pair; then
        results[index]=PASS
        output=
      else
        discard_pair
        failed=1
      fi
    done
    exit "$failed"
    ;;
  *)
    echo "usage: [REFERENCE_INSTANCE=N] reference.sh {up|down|ps|logs} [COMPOSE_ARGS...] | setup [SETUP_ARGS...] | record OUTPUT [SCENARIO] | record-checked SCENARIO OUTPUT [SCENARIO OUTPUT ...]" >&2
    exit 2
    ;;
esac
