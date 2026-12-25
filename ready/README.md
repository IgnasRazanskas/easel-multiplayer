# The ready-made server

This program runs every game that has its rules only in scripts, as [docs/scripts.md](../docs/scripts.md) describes. It is
compiled once for each system, so people who make such a game need no Rust. What is special about a game is in two
files that Easel makes: `server.json` and `scripts.js`.

A game with a `server/Cargo.toml` has Rust code of its own. Easel compiles that instead, and this is not used.

```sh
cargo build                              # for test/server-rules.test.ts
cargo build --release                    # the finished program, in target/release/
cargo build --release --features steam   # lets players join over Steam too
```

The first build downloads V8 as a finished library. The program has it inside, and needs no other files,
except the library of Steam with that feature.
