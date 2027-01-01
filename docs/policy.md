# Write a Policy

`agent-model-resolver` picks the best model and effort level for each subagent, according to a policy you write. The
caller states the size and effort of a task, and the policy ranks the models for it. The tool supports two harnesses (the
AI coding programs that run agents): Claude Code and OpenCode v2.

- **Size:** `s`, `m`, `l`, `xl`
- **Effort:** `low`, `medium`, `high`, `xhigh`, `max` (lowest to highest)

For the commands that read your policy, see [Usage](usage.md).

## File Locations

Put the policy in one of these places. The extension can be `toml`, `yaml`, `yml`, or `json`.

| Policy  | File                                                                                                   |
|---------|--------------------------------------------------------------------------------------------------------|
| User    | `$XDG_CONFIG_HOME/agent-model-resolver/policy.<ext>`, or `~/.config/...` if the variable is not set    |
| Project | `.agent-model-resolver.<ext>` in the repository root                                                   |

- A project policy fully replaces the user policy. The two are never combined.
- Two policy files in the same place are an error.

## Example

```toml
version = 1

[claude-code.sizes]
s = [{ family = "haiku" }, { family = "sonnet" }]
m = [{ family = "sonnet" }, { family = "opus" }]
l = [
  { family = "opus", effort = { low = "medium", max = "xhigh" } },
  { family = "sonnet" },
]
xl = [{ family = "fable" }, { family = "opus" }]

[opencode.sizes]
s = [{ family = "openai/gpt-luna" }, { family = "opencode/deepseek-flash-free" }]
m = [{ family = "openai/gpt-terra" }, { model = "opencode/big-pickle" }]
l = [
  { family = "openai/gpt-sol", effort = { max = "xhigh" } },
  { model = "openai/gpt-6.1-sol" },
  { family = "opencode/muse-ember-free" },
]
xl = [
  { family = "openai/gpt-astra" },
  { model = "openai/gpt-6.2-astra" },
  { family = "openai/gpt-sol" },
]

[opencode.ignore]
families = ["opencode/flint-free", "opencode/hy-flash-free"]
models = ["opencode/iceman-free"]
```

## Keys

`<harness>` is `claude-code` or `opencode`. `<size>` is `s`, `m`, `l`, or `xl`.

| Key                      | Meaning                                                                    |
|--------------------------|----------------------------------------------------------------------------|
| `version`                | Required. Must be `1`.                                                     |
| `<harness>.sizes.<size>` | Ranked list of [entries](#entry-keys). The first is best.                  |
| `<harness>.ignore`       | Optional. What to leave out of a report. See [Ignore Keys](#ignore-keys).  |

- Unknown keys are an error, at every level.
- The harness you use must have a section in the policy.

### Entry Keys

Each entry in a size's list is a table with these keys:

| Key      | Meaning                                                                                       |
|----------|-----------------------------------------------------------------------------------------------|
| `family` | A model family. Each entry has either `family` or `model`, never both.                        |
| `model`  | One exact model.                                                                              |
| `effort` | Optional. Maps a requested effort to the level to use. It can cover only some efforts.        |

For example, this entry uses the `opus` family, and runs it at `xhigh` when the caller asks for `max`:

```toml
{ family = "opus", effort = { max = "xhigh" } }
```

### Ignore Keys

The `ignore` table has these keys. Each one is an optional list:

| Key         | Meaning                                             |
|-------------|-----------------------------------------------------|
| `families`  | Families to leave out, written as in an entry.      |
| `providers` | Providers to leave out, such as `opencode`.         |
| `models`    | Exact models to leave out, written as in an entry.  |

These lists affect only the `unassigned_families` report of `list` (see [Output](usage.md#output)). They do not block
models.

## Families and Models

- `family` uses the newest active model of that family, by release date. Names that end in `-fast` or `-latest` are
  skipped.
- `model` pins one exact model. Any status except `deprecated` works.

| Harness     | How to write a value                                   | Limits                                  |
|-------------|--------------------------------------------------------|-----------------------------------------|
| Claude Code | `haiku`, `sonnet`, `opus`, `fable`                     | Use `family`. A `model` entry is skipped. |
| OpenCode    | `provider/name`, such as `openai/gpt-sol`              | The provider is required.               |

## Effort Rounding

1. The entry's `effort` map is used first, if it covers the requested effort.
2. Otherwise, the requested level is used if the model has it.
3. If not, the next higher level is used. If there is none higher, the highest level is used.

- `none` and `minimal` are never used.
- Extra levels, such as `persistent`, are used only through the map.
- A model with no usable level runs at its default, and `effort` is `null`.
- If the map names a level that cannot be used, you get a [warning](usage.md#warnings), and steps 2 and 3 apply.
