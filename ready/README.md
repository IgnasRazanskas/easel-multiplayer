# The ready-made files

What games without Rust code of their own use, so the people who make them need no Rust:

- **The server** is one program for each system. It runs every game that has its rules only in scripts, as
  [docs/scripts.md](../docs/scripts.md) describes. What is special about a game is in two files that Easel makes: `server.json` and `scripts.js`.
- **`movement.wasm`** is [predicted movement](../docs/prediction.md) for the page of a game. It is small enough to be here.

A game with a `server/Cargo.toml` has Rust code of its own. Easel compiles that instead, and these are not used.

## Making them

```sh
node ready/build.mjs                      # all that this computer can make
node ready/build.mjs windows movement     # only some of windows, windows-steam, linux, linux-steam and movement
cargo build                               # in ready/, a program for test/server-rules.test.ts
```

They go to `ready/dist/`, which is not in Git. Easel takes them from there if this package is
linked from its folder. Otherwise it downloads the programs that [programs.json](programs.json) names, and takes the `movement.wasm` of this folder, which
belongs to them. The first build downloads V8 as a finished library. On Windows, set
`CARGO_TARGET_DIR` to a folder on the drive of your user folder if this one is on another.

After a change in `server/crates/easel-net-core` or what it uses, make both the server and `movement.wasm` again: a game only predicts if the two are of the same
code. After a change in `rules/`, nothing has to be made, as each game brings that part itself.

## Releasing them

The checksums in `programs.json` have to be in the version that people get, so the files are published before it:

1. Run the workflow **Ready-made files** on GitHub with the name of a new release, such as `server-2`. It makes all files on Windows and Linux, and puts them in a draft.
2. Publish that draft. Never replace a file in it later, as older versions of this package go on using it.
3. Commit the `programs.json` and `movement.wasm` that the draft has too. Then tag the version.
