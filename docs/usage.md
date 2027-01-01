# Usage

`agent-model-resolver` picks the best model and effort level for each subagent, according to a policy. The caller states
the size and effort of a task, and the policy ranks the models for it. The tool supports two harnesses (the AI coding
programs that run agents): Claude Code and OpenCode v2.

- **Size:** `s`, `m`, `l`, `xl`
- **Effort:** `low`, `medium`, `high`, `xhigh`, `max` (lowest to highest)

The caller decides the size and effort of each task, and starts the subagent. The tool only answers which model and effort
level to use. To create the policy file, see [Write a Policy](policy.md).

## Commands

| Command   | What it shows                                     | Flags                                                     |
|-----------|---------------------------------------------------|-----------------------------------------------------------|
| `list`    | Every size at every effort, and unused families   | `--harness`, `--exclude-provider`                         |
| `resolve` | Ranked options for one size and effort            | `--size`, `--effort` (required), `--harness`, `--exclude-provider`, `--exclude` |

| Flag                 | Value                                                                |
|----------------------|----------------------------------------------------------------------|
| `--harness`          | `claude-code` or `opencode`                                          |
| `--exclude-provider` | A `provider` from the output. Can be repeated.                       |
| `--exclude`          | A `dispatch` value from the output. Can be repeated.                 |

```bash
# Check your policy from a normal shell
agent-model-resolver list --harness claude-code

# A call from a skill, inside a harness
agent-model-resolver resolve --size l --effort max
```

## When to Pass `--harness`

Skills and other automated callers leave it out. The harness is detected from the `CLAUDECODE` or `OPENCODE`
environment variable.

Pass it only:

- in a normal shell, for example to check a policy with `list`
- when an error asks for it (no harness or both harnesses were detected)

## Output

Both commands print JSON. This is `resolve --size l --effort max --harness opencode` with the
[example policy](policy.md#example), formatted for reading. Your models and paths can differ.

```json
{
  "harness": "opencode",
  "policy": "/home/alex/.config/agent-model-resolver/policy.toml",
  "exclusions": { "providers": [], "models": [] },
  "size": "l",
  "effort": "max",
  "options": [
    { "dispatch": "openai/gpt-6.2-sol#xhigh", "provider": "openai",
      "requested_effort": "max", "effort": "xhigh", "status": "active" },
    { "dispatch": "openai/gpt-6.1-sol#max", "provider": "openai",
      "requested_effort": "max", "effort": "max", "status": "active" },
    { "dispatch": "opencode/muse-ember-1.1-free#max", "provider": "opencode",
      "requested_effort": "max", "effort": "max", "status": "active" }
  ],
  "warnings": []
}
```

Use the first option. Pass its `dispatch` value to the harness.

- `effort` in an option is the level used. It is `null` when the model runs at its default.
- `provider` is always `anthropic` in Claude Code.
- `status` is what OpenCode reports. It is `null` in Claude Code.
- `list` has no `size`, `effort`, or `options`. It has `sizes` (size, then effort, then options) and
  `unassigned_families` (each with `name` and `message`): families that the policy neither uses nor ignores.

## Exit Codes

| Code | Meaning                                                                                     |
|------|---------------------------------------------------------------------------------------------|
| 0    | Success. There can still be warnings.                                                       |
| 1    | No usable option: for the size (`resolve`), or for any of the four sizes (`list`). The full result is printed. |
| 2    | Any other error.                                                                            |

## Warnings

Read `warnings` even when the exit code is 0. Each has a `code` and a `message`.

| Code                   | Meaning                                                      |
|------------------------|--------------------------------------------------------------|
| `unusable_entry`       | A policy entry matches no usable model and was skipped.      |
| `repeated_model`       | An entry gives the same model as an earlier one.             |
| `ambiguous_family`     | Several newest models share a date. The first by name is used. |
| `unknown_effort_level` | The `effort` map names a level that cannot be used.          |
| `unmatched_exclusion`  | An exclusion matches nothing in the policy. Check for a typo. |

## Errors

Errors are JSON too, including wrong flags. Only `--help` and `--version` print plain text.

```json
{ "error": { "code": "harness_not_detected",
    "message": "No harness was detected. Pass `--harness claude-code` or `--harness opencode`." } }
```

| Area     | Codes                                                                                          |
|----------|------------------------------------------------------------------------------------------------|
| Call     | `usage`, `harness_not_detected`, `harness_ambiguous`                                           |
| System   | `current_folder_unreadable`, `home_not_set`                                                    |
| Policy   | `policy_not_found`, `policy_conflict`, `policy_unreadable`, `policy_invalid`, `policy_version_unsupported`, `policy_harness_missing` |
| OpenCode | `opencode_not_run`, `opencode_failed`, `opencode_answer_invalid`                               |

## After a Provider Error

Call `resolve` again with an exclusion:

| Situation                              | Pass                                                                     |
|----------------------------------------|--------------------------------------------------------------------------|
| Quota used up, or provider down        | `--exclude-provider openai`                                              |
| A problem with one model               | `--exclude "openai/gpt-6.2-sol#xhigh"`                                   |
| Any provider error in Claude Code      | `--exclude opus`                                                         |
| Unclear error                          | `--exclude` first, then `--exclude-provider` if that provider fails again |

- The tool stores nothing. Pass all exclusions again on each call.
- A failed task is not a reason to switch models.
- `list` does not accept `--exclude`.
- `--exclude` removes the model at every effort.
- If a `family` entry gave the excluded model, the whole entry is skipped. Older family models are not tried.
