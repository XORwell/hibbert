# Changelog

## Unreleased

- 0.1.0: first version. `hibbert diagnose` names the cause of a stopped
  agent loop from its break record (version 1, `BREAK-RECORD.md`): one of
  `missing_secret`, `missing_dependency`, `no_network`, `opaque_check`,
  `contradiction`, or `unknown`, with the lines that support it. Fixed
  patterns, no model. `hibbert remedy` looks up the operator's command for
  the named cause and runs it with `--run`. `hibbert causes` prints the
  list. Causes version 1.
