# Contract quality gates

The contracts workspace runs `cargo fmt --check`, Clippy, tests, `cargo-audit`,
and `cargo-deny` in CI. New pedantic lint allowances must be narrow, include a
reason beside the attribute, and avoid hiding dead code. Unused error variants
and helpers should be removed only after repository-wide references are checked
so public error numbering and generated bindings remain stable.
