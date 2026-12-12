#!/usr/bin/env bash
# Codex Cloud from the command line, for the deputy (skills/deputy/dispatch.md, 4c).
#
#   codex-cloud.sh new       <dir> <env id> [model]    run <dir>/brief.md as a new cloud task
#   codex-cloud.sh follow-up <dir> <thread> [model]    run <dir>/brief.md as the thread's next turn
#   codex-cloud.sh read      <dir> <thread>            the thread's state and last final message
#
# <dir> is a folder of its own per job (in the deputy's scratchpad). The job writes there:
#   thread        the cloud thread id (new and follow-up), as soon as the task starts
#   events.jsonl  codex's JSONL events;  err.log  its stderr;  last.md  the final message
# and prints one outcome line on stdout:
#   DONE <thread>           finished; the final message is <dir>/last.md
#   RUNNING <thread>        read only: the thread still has a turn in progress
#   FAILED <thread|-> <why> anything else (the last error line)
#   OLD_CLI <version>       codex older than 0.175.0: no `exec --cloud`
# Exit 0 for DONE and RUNNING, 1 otherwise.
#
# new and follow-up wait until the cloud turn ends, which can take hours: start them with
# run_in_background. Killing this script does not stop the cloud turn; `read` finds it again.
# The model defaults to gpt-6-sol (the human, 2026-11-28). --cloud takes no
# --cyber-access-program: Daybreak comes with the account, as on the web.
set -uo pipefail

MIN_VERSION=0.175.0
DEFAULT_MODEL=gpt-6-sol
CODEX=${CODEX:-codex}

usage() { sed -n '2,6p' "$0" >&2; exit 2; }

job=${1:-}; dir=${2:-}
[ -n "$job" ] && [ -n "$dir" ] || usage
mkdir -p "$dir" || exit 2

version=$("$CODEX" --version 2>/dev/null | awk '{print $NF}')
if [ -z "$version" ] || [ "$(printf '%s\n%s\n' "$MIN_VERSION" "$version" | sort -V | head -1)" != "$MIN_VERSION" ]; then
  echo "OLD_CLI ${version:-none}"; exit 1
fi

# The job folder is no Git repository, hence --skip-git-repo-check. Codex's cloud commands
# have written ./error.log (with the account id) into the working directory: run from the job
# folder and remove it afterwards.
cd "$dir" || exit 2
trap 'rm -f -- error.log' EXIT
rm -f -- last.md

thread_of_events() {
  sed -n 's/.*"type":"thread.started","thread_id":"\([^"]*\)".*/\1/p' events.jsonl 2>/dev/null | head -1
}

finish() {  # $1: codex's exit status, $2: thread id or empty
  local status=$1 thread=${2:--}
  if [ "$status" -eq 0 ] && [ -s last.md ] && ! grep -q '"type":"turn.failed"' events.jsonl 2>/dev/null; then
    echo "DONE $thread"; exit 0
  fi
  if grep -q 'active turn' err.log 2>/dev/null; then
    echo "RUNNING $thread"; exit 0
  fi
  local why
  why=$(grep -v '^Reading additional input from stdin' err.log 2>/dev/null | tail -1)
  [ -n "$why" ] || why=$(grep -o '"type":"turn.failed".*' events.jsonl 2>/dev/null | tail -1)
  echo "FAILED $thread ${why:-exit $status, no final message}"; exit 1
}

case "$job" in
  new)
    env=${3:-}; model=${4:-$DEFAULT_MODEL}
    [ -n "$env" ] && [ -s brief.md ] || usage
    rm -f -- thread
    "$CODEX" exec --skip-git-repo-check --cloud --env "$env" -m "$model" --json -o last.md - \
      < brief.md > events.jsonl 2> err.log
    status=$?
    thread=$(thread_of_events); [ -n "$thread" ] && printf '%s\n' "$thread" > thread
    finish "$status" "$thread"
    ;;
  follow-up)
    thread=${3:-}; model=${4:-$DEFAULT_MODEL}
    [ -n "$thread" ] && [ -s brief.md ] || usage
    printf '%s\n' "$thread" > thread
    "$CODEX" exec resume --skip-git-repo-check "$thread" --cloud -m "$model" --json -o last.md - \
      < brief.md > events.jsonl 2> err.log
    finish $? "$thread"
    ;;
  read)
    thread=${3:-}
    [ -n "$thread" ] || usage
    "$CODEX" exec resume --skip-git-repo-check "$thread" --cloud --json -o last.md \
      "Repeat your previous final message verbatim, nothing else. Run no command and change no file." \
      < /dev/null > events.jsonl 2> err.log
    finish $? "$thread"
    ;;
  *) usage ;;
esac
