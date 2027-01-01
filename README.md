# agent-model-resolver

A command-line tool that picks the best model and effort level for each subagent, according to a policy you write.

Agents and skills can ask for a model by the size and effort of a task, instead of by name. The policy decides which
model that is, so you can change it in one place.

It supports two harnesses (the AI coding programs that run agents): Claude Code and OpenCode v2.

- **Size:** `s`, `m`, `l`, `xl`
- **Effort:** `low`, `medium`, `high`, `xhigh`, `max` (lowest to highest)

The caller decides the size and effort of each task, and starts the subagent. The tool only answers which model and effort
level to use.

## Install

Download the archive for your system from the
[latest release](https://github.com/MrPointer/agent-model-resolver/releases/latest), and put the `agent-model-resolver`
program from it in a folder on your `PATH`, such as `~/.local/bin`.

| System                | Archive name ends in   |
|-----------------------|------------------------|
| macOS (Apple Silicon) | `darwin-arm64.tar.gz`  |
| Linux (ARM)           | `linux-arm64.tar.gz`   |
| Linux (x86-64)        | `linux-amd64.tar.gz`   |

To build from source instead, install [rustup](https://rustup.rs), then run this in a clone of the repository:

```bash
cargo install --locked --path .
```

## Quick Start

Save this Claude Code policy as `~/.config/agent-model-resolver/policy.toml`. If `XDG_CONFIG_HOME` is set, use
`$XDG_CONFIG_HOME/agent-model-resolver/policy.toml` instead. Each list is ranked, with the best model first.

```toml
version = 1

[claude-code.sizes]
s = [{ family = "haiku" }]
m = [{ family = "sonnet" }]
l = [{ family = "opus" }, { family = "sonnet" }]
xl = [{ family = "fable" }, { family = "opus" }]
```

Then ask for a model from a normal shell:

```bash
agent-model-resolver resolve --size l --effort high --harness claude-code
```

The output, shortened to the important fields:

```json
{
  "options": [
    { "dispatch": "opus", "effort": "high" },
    { "dispatch": "sonnet", "effort": "high" }
  ],
  "warnings": []
}
```

Use the first option.

## Usage

### Check Your Policy

`list` shows the ranked options for every size and effort:

```bash
agent-model-resolver list --harness claude-code
```

### Get a Model for a Task

Call `resolve` before you start a subagent:

```bash
agent-model-resolver resolve --size l --effort high
```

This call has no `--harness`, because the tool detects the harness it runs in. Pass the flag in a normal shell, or when an
error asks for it.

### Switch Models After a Failure

Call `resolve` again, and leave out what failed:

```bash
# One model
agent-model-resolver resolve --size l --effort high --exclude opus

# A whole provider, in a harness that can use several, such as OpenCode
agent-model-resolver resolve --size l --effort high --exclude-provider openai
```

The tool stores nothing, so pass the same exclusions on every later call.

### Read the Result

The output is always JSON, except for `--help` and `--version`. Read `warnings` even after a success.

| Exit Code | Meaning                                                                       |
|-----------|-------------------------------------------------------------------------------|
| 0         | Success                                                                       |
| 1         | No usable option for the requested size, or for at least one size with `list` |
| 2         | Any other error                                                               |

## Documentation

- [Write a Policy](docs/policy.md): file locations, a full example for both harnesses, keys, and effort rounding
- [Usage](docs/usage.md): every flag and output field, warning and error codes, and which exclusion fits which error

## Development

Requires [rustup](https://rustup.rs). The toolchain is set in `rust-toolchain.toml`.

```bash
cargo run -- list --harness claude-code
```

Run these checks before you finish a change:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## License

[MIT](LICENSE)
