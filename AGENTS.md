# agent-model-resolver

A Rust command-line tool that resolves the correct model configuration for a subagent.
The entry point is `src/main.rs`.

## Checks

CI runs these on Linux and macOS. Run them before finishing a change:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
