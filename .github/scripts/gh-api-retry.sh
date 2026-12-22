#!/usr/bin/env bash
set -euo pipefail

max_attempts="${GH_API_RETRY_MAX_ATTEMPTS:-4}"
delay="${GH_API_RETRY_INITIAL_DELAY:-2}"

attempt=1
while true; do
  out_file="$(mktemp)"
  err_file="$(mktemp)"
  if gh api "$@" >"$out_file" 2>"$err_file"; then
    cat "$out_file"
    cat "$err_file" >&2
    rm -f "$out_file" "$err_file"
    exit 0
  else
    status=$?
  fi
  cat "$err_file" >&2
  err_text="$(cat "$err_file")"
  rm -f "$out_file" "$err_file"

  retryable=0
  if [[ "$err_text" =~ \(HTTP\ 5[0-9]{2}\) ]]; then
    retryable=1
  elif [[ ! "$err_text" =~ \(HTTP\ [0-9]{3}\) ]] && [[ "$err_text" =~ (EOF|timeout|timed\ out|connection\ reset|connection\ refused|temporary\ failure|network\ is\ unreachable|no\ such\ host|TLS\ handshake|broken\ pipe|GOAWAY|stream\ error) ]]; then
    retryable=1
  fi

  if [ "$retryable" -eq 1 ] && [ "$attempt" -lt "$max_attempts" ]; then
    echo "gh api transient failure on attempt ${attempt}/${max_attempts}; retrying in ${delay}s..." >&2
    sleep "$delay"
    attempt=$((attempt + 1))
    delay=$((delay * 2))
    continue
  fi

  exit "$status"
done
