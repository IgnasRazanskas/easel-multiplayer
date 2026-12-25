# The server of this game

This program runs the game for all players. It needs [Rust](https://rustup.rs), but no PlayCanvas and
no graphics card. The server button next to Play in Easel runs it. Or in this folder:

```sh
cargo run                  # a server, which games join with app.network.connect()
cargo run -- companion     # lets a game on this computer host, with app.network.host()
cargo run -- --help        # all options
cargo build --release      # the finished program, in target/release/
```

**Build Game** in Easel makes the finished program too, in a folder with all it needs.

With `--features steam` after `run` or `build`, players can also join over Steam.

- `server.json` says which scene runs, what players get, and on which port.
- `src/main.rs` has the code of this game. Add a behaviour for each kind of object there.
- `crates/` belongs to packages of Easel. Those that start with `easel-` are from Multiplayer: **File ▸ Add Multiplayer Server…** replaces
  their files by newer ones. The others are the server code of other packages, which Easel copies there. Commit them all, and change none.
