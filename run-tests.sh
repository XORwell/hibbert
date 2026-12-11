#!/bin/bash
# The tests of hibbert. No model calls, no network.
#
#   ./run-tests.sh
#
# 1. rustfmt and clippy (warnings are errors);
# 2. the unit tests (src/) and the command-line tests (tests/cli.rs) on the
#    fixture records in fixtures/;
# 3. the fixture records against schema/break-record.schema.json (skipped
#    without the Python package jsonschema);
# 4. the wiring the README shows: a break record on stdin, as a supervisor's
#    on_break command gets it.
set -uo pipefail
cd "$(dirname "$0")" || exit 1
fail=0
step() { echo "== $1"; shift; "$@" || { echo "FAILED: $*"; fail=1; }; }

step "rustfmt" cargo fmt --check
step "clippy" cargo clippy --release --all-targets -- -D warnings
step "build" cargo build --release
step "unit and command-line tests" cargo test --release

if python3 -c 'import jsonschema' 2>/dev/null; then
  step "fixtures against the schema" python3 - <<'PY'
import json, pathlib, sys
import jsonschema
schema = json.loads(pathlib.Path("schema/break-record.schema.json").read_text())
jsonschema.Draft202012Validator.check_schema(schema)
for f in sorted(pathlib.Path("fixtures").glob("*.break.json")):
    jsonschema.validate(json.loads(f.read_text()), schema)
try:
    jsonschema.validate({"version": 2}, schema)
except jsonschema.ValidationError:
    sys.exit(0)
sys.exit("a record of another version passed the schema")
PY
else
  echo "skipped: fixtures against the schema (python3 with jsonschema missing)"
fi

H=target/release/hibbert
wired() {
  local out
  out=$(WIGGUM_BREAK_RECORD=fixtures/missing-secret.break.json "$H" diagnose - <fixtures/missing-secret.break.json) || return 1
  [[ "$(head -1 <<<"$out" | cut -d: -f1)" == "CAUSE missing_secret (from the check)" ]] || return 1
  "$H" diagnose - <fixtures/unknown.break.json >/dev/null
  [[ $? == 1 ]]
}
step "a record on stdin, as on_break hands it over" wired

if [[ $fail == 0 ]]; then echo "all passed"; else echo "FAILED"; fi
exit $fail
