# Contributing

1. `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test` must pass.
2. Behavior changes that touch the chip need a reference: a TI datasheet or user's guide,
   or the behavior of cc-tool.
3. Hardware operations that write to a chip must be tested on a board you own, and the board
   and chip must be stated in the pull request.
