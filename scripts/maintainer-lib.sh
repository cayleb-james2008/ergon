# Shared by the steps of .github/workflows/maintainer.yml (sourced, never run by itself).
T="$RUNNER_TEMP/ticket.json"
N="$(jq -r .number "$T" 2>/dev/null || echo 0)"
TITLE="$(jq -r .title "$T" 2>/dev/null || true)"

# say <label> <text>: tell the issue (and the run summary) what happened, and label it.
say() {
  local label="$1"; shift
  printf '%s\n' "$*" | tee -a "$GITHUB_STEP_SUMMARY"
  [ "$N" = 0 ] && return 0
  gh issue comment "$N" --body "$*" >/dev/null || true
  gh label create "$label" --force >/dev/null 2>&1 || true
  gh issue edit "$N" --add-label "$label" >/dev/null || true
}

# clean cargo ...: run with nothing but the toolchain in the environment, so code under test never sees a token or a key.
clean() {
  env -i PATH="$PATH" HOME="$HOME" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" ERGON_NO_OPEN=1 CARGO_TERM_COLOR=never "$@"
}

# push <branch> [more git push args]: push with the job's token.
push() { gh auth setup-git >/dev/null 2>&1; git push -q origin "$@"; }
