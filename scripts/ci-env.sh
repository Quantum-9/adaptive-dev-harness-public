set -eu
printf 'CARGO_HOME=%s/cargo\nRUSTUP_HOME=%s/rustup\n' "$RUNNER_TEMP" "$RUNNER_TEMP" >>"$GITHUB_ENV"
printf '%s/cargo/bin\n' "$RUNNER_TEMP" >>"$GITHUB_PATH"
