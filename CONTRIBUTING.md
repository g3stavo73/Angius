# Contributing

Angius is a Rust library. Keep changes modular and avoid adding a CLI or a
frontend before the machine engine is solid.

Before submitting a change:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Integration tests that need QEMU or a guest image must remain conditional and
must print a clear skip message when their dependencies are unavailable. Do not
report a guest as booted from command generation alone.
