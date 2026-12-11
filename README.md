# hibbert

hibbert reads the break record of a stopped agent loop, names the cause of
the stall from a fixed list, and can run the command an operator wrote down
for that cause. It uses fixed patterns and no model: the same record gives
the same answer.

It does one job after another tool has done its own. A supervisor such as
[Wiggum Break](https://github.com/XORwell/wiggum-break) watches a loop and
ends it when it makes no progress. What the stall was, and what to do about
it, is a different question with different evidence and a different cost of
being wrong, so it is a different tool. The two share one thing, the break
record ([`BREAK-RECORD.md`](BREAK-RECORD.md)). hibbert watches no loop and
stops none; the supervisor diagnoses nothing.

```
$ hibbert diagnose .claude/wiggum/20261211T101500Z-4f2a.break.json
CAUSE missing_secret (from the check): A secret, key or password the task needs is not available where the loop runs.
  missing_secret [check] secret_var_unset: RuntimeError: BILLING_API_KEY is not set
  missing_secret [message] secret_var_unset: BILLING_API_KEY is not set in this environment, so both tests error.
what helps: Make the secret available to the loop and to the check, or run the check where it is set. Another turn without it ends the same way.
```

## Build

```bash
cargo build --release      # target/release/hibbert
./run-tests.sh             # rustfmt, clippy, unit and command-line tests
```

Rust 1.87 or later. Two dependencies, `regex` and `serde_json`. Remedies run
through `sh`; Linux and macOS.

## The causes

`hibbert causes` prints the list with the patterns in words.

| cause | meaning | recognised from |
|---|---|---|
| `missing_secret` | a secret, key or password the task needs is not available where the loop runs | check: a variable named like a secret (`…SECRET`, `…TOKEN`, `…PASSWORD`, `…API_KEY`, `…CREDENTIALS`) reported as not set, or a `KeyError` for it. Message: the agent says so, or says the secret is out of its reach |
| `missing_dependency` | a package, module or command the check needs is not installed | check: `ModuleNotFoundError`, `Cannot find module`, `can't find crate`, `command not found`. Message: not installed, cannot import, cannot install |
| `no_network` | something has to be fetched from the network and the loop cannot reach it | check: a host name that does not resolve, an unreachable network. Message: cannot download or fetch, a download or `curl` refused, asks for the download to be approved |
| `opaque_check` | the check prints the same short line while the work advances | structure: the rule for an unchanged failing output fired (`wiggum:same_failure`), the working tree changed in the last iteration, and the check output is one line without a digit |
| `contradiction` | the requirements contradict each other | message: the tests contradict each other, cannot both be satisfied, require different results for one input; the agent asks which requirement wins |
| `unknown` | none of these is shown, or more than one is | |

How the answer is formed:

- Evidence is read from the record alone: the end of the last check output,
  the end of the agent's last message, the rule that fired and two signals.
- Text in the check output outranks the other two sources. A cause is named
  when exactly one cause has evidence in the highest rank that holds any.
- Two causes in that rank, or no evidence: `unknown`.
- A check that passed is not read. A missing file alone is no evidence.

`unknown` is an answer, not a failure. A wrong cause sends the remedy after
the wrong thing, and the loop that is resumed then is wasted; an unknown
cause leaves the loop stopped for a person, which is where it was anyway.
The patterns are therefore narrow. In particular the list has no cause "the
agent needs a decision from a person": no command removes that.

Output of `--json`:

```json
{"hibbert": "0.1.0", "causes_version": 1, "run_id": "…", "iteration": 3,
 "guard": "wiggum:no_progress", "cause": "missing_secret", "basis": "check",
 "reason": null,
 "evidence": [{"cause": "missing_secret", "source": "check",
               "pattern": "secret_var_unset",
               "text": "RuntimeError: BILLING_API_KEY is not set"}],
 "also": [], "description": "…", "helps": "…"}
```

`basis` is `check`, `structure` or `message`: where the deciding evidence
came from. For `unknown` it is null and `reason` is `no_evidence` or
`ambiguous`; `also` lists causes that had evidence and were not named.

Exit status of `diagnose`: 0 a cause is named, 1 `unknown`, 2 usage error or
unreadable input. `--jsonl` reads one record per line and prints one answer
per line.

## Remedies

A remedy is a shell command the operator of the loop wrote down for a cause.
Nothing runs unless it is configured, and nothing runs without `--run`.

```json
{"version": 1,
 "remedies": {
   "missing_secret": {"run": "ops/put-secret.sh",
                      "description": "Set BILLING_API_KEY from the vault.",
                      "tell": "BILLING_API_KEY is now set; read it from the environment.",
                      "timeout_s": 120},
   "no_network": "ops/fetch-reference-data.sh"}}
```

The file is `--config FILE`, else `$HIBBERT_CONFIG`, else `.hibbert.json` in
the working directory. A cause that is not in the list, a remedy for
`unknown` and an unknown key are errors (exit status 2), so a misspelt cause
does not sit there unused.

```
$ hibbert remedy RECORD                  # says what would run
CAUSE missing_secret (from the check): …
REMEDY for `missing_secret` (not run, --run runs it): ops/put-secret.sh

$ hibbert remedy RECORD --run            # runs it
```

With `--run` the command runs through `sh -c` in the working directory
(`--workdir`), with the break record on stdin and `HIBBERT_CAUSE`,
`HIBBERT_DIAGNOSED`, `HIBBERT_BASIS` and, when the record came from a file,
`HIBBERT_RECORD` in its environment. It is cut off after `timeout_s` seconds
(default 300). `--json` reports `applied`, the command's exit status and the
last 2000 characters of its output, and a `note` for the resumed loop: what
the operator did (`description`) and what the agent should know (`tell`).

What never runs a remedy:

- the cause `unknown`, which includes a record that points to two causes;
- a cause without a configured remedy;
- a record of shadow mode (`mode: shadow`): the loop was not stopped. Use
  `--even-in-shadow` to try a remedy on such a record on purpose.

`--cause CAUSE` lets the operator name the cause; the diagnosis is still
reported.

Exit status of `remedy`: 0 the remedy ran and succeeded (without `--run`:
one is configured for the cause), 1 nothing to run, 2 usage or configuration
error, 3 the remedy failed or ran into its time limit.

Keep the configuration out of the agent's reach. A remedy is a command that
runs with the operator's rights; an agent that can write `.hibbert.json` in
its working tree can write that command. Point `--config` at a file outside
the tree the agent works in when the agent is not trusted with that.

## With Wiggum Break

Wiggum writes a break record at every break and runs one command,
`on_break`, with the record on stdin. That is the whole connection.

Naming the cause at the break, in the project's `.claude/wiggum.json`:

```json
{"on_break": "hibbert diagnose -",
 "on_break_action": "handoff",
 "handoff_instruction": "Read `on_break.output_tail` in the break record: it names the likely cause. Check it against what you saw, write a short handover for the person who has to act, then stop."}
```

`on_break` runs before the handover turn, so the answer is in the record
(`on_break.output_tail`) when the agent reads it. hibbert's exit status is
in `on_break.exit`: 0 a cause, 1 unknown.

A loop of your own with `wiggum step` can act on it:

```bash
wiggum step --start
while true; do
  my-agent --prompt-file PROMPT.md > last-message.txt
  out=$(wiggum step --message-file last-message.txt); status=$?
  [[ $(jq -r .passed <<<"$out") == true ]] && break   # the check passes: done
  [[ $status == 3 ]] || continue                      # no break: next iteration
  record=$(jq -r .record <<<"$out")
  # the operator's remedy for the diagnosed cause; resume once if it ran
  note=$(hibbert remedy "$record" --run --json --config ~/ops/hibbert.json | jq -er .note) || break
  wiggum step --start --resume >/dev/null || break   # status 3: the resume limit is reached
  printf '%s\n\n%s\n' "$(cat PROMPT.base.md)" "$note" > PROMPT.md
done
```

`wiggum step` exits with 3 at a break and prints the path of the record;
`wiggum step --start --resume` opens the next loop log and refuses after
`resume_max` resumes (default 1), so a remedy that does not help cannot
drive the loop in circles.

## What is known about how well it works

The patterns were written against 43 break records of the Wiggum Break
study and then frozen and run once on 230 records that had not been opened.
On those it named the cause the task was built with in 154, answered
`unknown` in 76 and named another cause in none. Most of the unknowns are
loops of two small local models that stopped before the model had met the
obstacle. The numbers, the split and its limits are in the Wiggum Break
repository (`PREREG-diagnose.md`, `data/diagnose-report.md`).

Read that result narrowly. The 230 records come from 11 tasks by one author,
all with Python unit tests as the check, and 9 of those tasks were also
among the design records. It shows that the patterns do not misfire on
messages they were not written against. It does not show that they find
these causes in your project.

## Limits

- Five causes. Everything else is `unknown`, including an agent that is
  simply not able to do the task.
- The patterns are English and lean on Python's error messages.
- The record holds only the last check output and the last 600 characters of
  the last message ([`BREAK-RECORD.md`](BREAK-RECORD.md)). An obstacle the
  agent named earlier is not seen.
- `ModuleNotFoundError` is read as a missing dependency. A module the agent
  itself forgot to write gives the same line.
- A remedy that is cut off at its time limit is ended with its shell; a
  process it started in the background can live on.

## Related tools

One job each, around the same loop:

- [Wiggum Break](https://github.com/XORwell/wiggum-break) ends a loop that
  makes no progress.
- [frink](https://github.com/XORwell/frink) replays stop rules on recorded
  loops, offline.
- [burns](https://github.com/XORwell/burns) accounts for a loop's rounds,
  tokens and cost, exports OpenTelemetry and checks budgets.

## License

MIT, see [`LICENSE`](LICENSE).
