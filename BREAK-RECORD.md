# The break record, version 1

The break record is the interface between a supervisor that ends an agent
loop and hibbert. It is the only coupling: hibbert reads the record, the
supervisor knows nothing of hibbert.

This file describes the record as [Wiggum Break](https://github.com/XORwell/wiggum-break)
writes it (plugin 0.1.0, binary 0.6.0: `<loop id>.break.json` next to the
loop log, written by the Stop hook, by `wiggum step` and by
`wiggum step --break`). The JSON Schema is `schema/break-record.schema.json`.
Any tool that writes a JSON object of this shape can hand a break to hibbert.

## Fields

`used` says whether `hibbert diagnose` reads the field. Everything else is
ignored, and so is any field not listed here. A field hibbert uses may be
missing: that piece of evidence is then absent, which makes `unknown` more
likely and never an error. The one hard requirement: if `version` is there,
it has to be `1`.

| Field | Type | Used | Content |
|---|---|---|---|
| `version` | integer | yes | `1` |
| `run_id` | string or null | echoed | id of the loop |
| `at` | string | no | UTC time of the break |
| `project` | string | no | directory of the project |
| `iteration` | integer | echoed | the iteration after which the loop was broken |
| `mode` | string | yes | `enforce`: the loop was stopped. `shadow`: it was only recorded and the loop went on; `hibbert remedy --run` does nothing for such a record |
| `action` | string | no | `stop`, `handoff` or `record` |
| `guard` | string | yes | id of the rule that broke the loop (`wiggum:no_progress`, `wiggum:same_failure`, or a rule of the caller) |
| `message` | string | no | the rule's message |
| `fired` | array of `{guard, message}` | yes | every rule that fired |
| `signals.unchanged_workspace_streak` | integer | yes | iterations in a row at the end in which the working tree did not change; `0`: it changed in the last one |
| `signals.same_check_output_streak` | integer | yes | failing checks in a row at the end with the same output |
| `signals.iterations`, `signals.check_fail_streak`, other signals | integer | no | |
| `check.command` | string | no | the check |
| `check.passed` | boolean or null | yes | a check that passed is not read for evidence |
| `check.code` | integer or null | no | its exit status |
| `check.output_tail` | string | yes | the last 2000 characters of its output |
| `agent.message_tail` | string | yes | the last 600 characters of the agent's last message |
| `workspace.hash`, `workspace.changed_files`, `workspace.diff_file` | | no | state of the working tree |
| `log` | string | no | path of the loop's event log |
| `on_break` | object | no | added by Wiggum after its `on_break` command ran: `command`, `exit`, `duration_ms`, `timed_out`, `output_tail`. When hibbert is that command, its answer is in `on_break.output_tail` |
| `handoff` | object | no | added when a handover turn was given: `number`, `max`, `instruction` |

## An event log instead of a record

`hibbert diagnose` and `hibbert remedy` also take a loop's event log (JSON
lines). The last `wiggum.break` event is the break; its `data` holds `guard`,
`fired`, `signals`, `mode` and `iteration`. The check and the message are
those of the events `check.result` (`data.passed`, `data.output_tail`) and
`agent.complete` (`data.message_tail`) with the same `data.iteration`. A log
without a `wiggum.break` event has nothing to diagnose (exit status 2). The
record and the log of one break give the same answer.

## How the record reaches hibbert

Wiggum runs one command per break, `on_break`, in the project directory,
with the record on stdin and its path in `WIGGUM_BREAK_RECORD`. It runs for
the plugin's Stop hook, for `wiggum step` and for `wiggum step --break`, in
both modes. Its exit status and the last 2000 characters of its output are
written back into the record (`on_break`). See the README for the wiring.

## What the record does not hold

Known limits of version 1, for whoever writes the next version:

- Only the last iteration is in the record: one check output, one message.
  What the agent said two turns earlier is not there.
- 600 characters of the message. An agent that names the obstacle first and
  then lists next steps can push the naming out of the tail.
- The signals say how long the tree has been unchanged, not in which
  iterations it changed.
- No field names the tool and version that wrote the record.
- `check.output_tail` and `agent.message_tail` can hold absolute paths and
  whatever the check or the agent printed.
