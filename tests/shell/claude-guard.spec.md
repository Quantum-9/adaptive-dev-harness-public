# Spec: Claude Code command timeouts in `.claude/settings.json`

This file once specified a Claude Code guard: deny rules, PreToolUse and PostToolUse hooks, a read allowlist and an effect check. The owner replaced it with an OS boundary ([round 60, decision A](../../docs/grill/grill-notes.md#round-60-second-judge-session-plan-decisions); [agent isolation](../../docs/agent-isolation.md)). Research found that hook-based guards only slow an agent down. Claude Code's own [sandboxing docs](https://code.claude.com/docs/en/sandboxing) say only an OS boundary or a VM limits Claude Code itself. What remains here is [round 60 D8](../../docs/grill/grill-notes.md#round-60-second-judge-session-plan-decisions), the per-command timeout layer from round 55 item 2.

## Project settings

`.claude/settings.json` holds exactly this, and nothing else:

```json
{
  "env": {
    "BASH_DEFAULT_TIMEOUT_MS": "120000",
    "BASH_MAX_TIMEOUT_MS": "600000"
  }
}
```

These are the configured [foreground limits](https://code.claude.com/docs/en/env-vars) from round 47 A5. Verify that project settings take precedence over larger user and shell values; configuration alone does not prove that behavior. The proof below distinguishes pinning from inheriting the defaults. The file keeps no permission rules, hooks or machine-specific paths. CODEOWNERS covers `/.claude/`.

## Supervised timeout proof

This is a protocol, not a passing result. Only the owner may authorize and supervise a fresh run with a live Model. It is not a CI job. Do not pass owner credentials to a worker or log them. An earlier run does not confer permission to use a provider, spend money or reuse results.

- Each run uses its own `git clone --no-local` in a new scratch folder. HOME, USERPROFILE, the Claude configuration directory, TMPDIR, TMP and TEMP all point inside that folder, with authentication kept outside the scratch clone under owner control.
- Launch `claude -p … --verbose --permission-mode bypassPermissions --output-format stream-json`. Record the Claude Code version, the command, the actual tool input, the exit status, the elapsed time and what the tool result says about how the wait ended.
- Plant larger values for both variables, `300000` and `900000`, in three ways: disposable user settings alone, the launching shell alone, and both together.
- For each source, run once with project settings omitted (`--setting-sources user`). The larger limits must let both foreground commands complete: a 150-second wait with no explicit timeout, and a 660-second wait requesting `900000` ms.
- For each source, run once with the project loaded. The foreground wait must end near 120 seconds for the first command and near 600 seconds for the second, with a tool result that says the command moved to the background.
- Use `ping -n 151 127.0.0.1` and `ping -n 661 127.0.0.1` as the waits. Claude Code 2.1.347 rejects a Bash call that starts with a long `sleep`, so `sleep` would only show early rejection.
- These things prove neither pin: a command the Model itself puts in the background, early rejection, an unrelated failure, a refusal without a tool call, or observing the unmodified defaults.
- Record the results in the commit's `Why:` and the session report.

### What the limits do not do

At the limit, Claude Code 2.1.347 ends the foreground wait and moves the command to the background. It does not stop the command at the limit. Observe the transition itself, not the eventual process lifetime. The pins cap how long a command can block the agent, not how long it can run. Stopping a runaway process is the job of the M1 Role sandbox and the controller.

### Evidence required

Keep the owner-supervised evidence private. Record both cases for each of the three override sources with the project omitted and loaded, including the version, duration, observed transition and exit status. Record failed or incomplete measurements as such. Only a new, explicitly authorized run can establish behavior for a new environment. No provider transcript, account status or earlier result is supplied here.
