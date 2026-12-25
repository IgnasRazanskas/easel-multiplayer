# Multiplayer

A package for the [Easel](https://github.com/IgnasRazanskas/easel-editor) editor that lets several
players share a game. It has two parts:

- The **server** is a program in Rust that Easel adds to `server/` of a project. It needs no graphics
  card: it reads the scenes of the game, simulates the physics with Rapier, spawns what everyone shares
  and tells every game what changed.
- The **game** connects with `app.network.connect()`. Objects that all players share have the component
  **Network Object**, and scripts use `entity.network` for who owns an object, its variables and calls.

The server runs on a computer of its own, or in the background of one player's game, also over Steam.

## Installing it

Open **Packages** in the Project panel of Easel, choose **Add from Git…** with the address of this
repository, or **Add from Folder…** with a copy of it on your computer, then **Import** and **Allow**.
Easel asks whether it may:

| It wants to                                         | For                                               |
| --------------------------------------------------- | ------------------------------------------------- |
| Run programs on this computer                       | Building and running the server with Rust         |
| Change files of the project outside of `public/`    | Adding `server/`                                  |
| Add to Build Game                                   | Making the finished server, for Windows and Linux |
| Give the AI Code panel instructions, docs and tools | Telling the AI how to write multiplayer games     |

The server needs [Rust](https://rustup.rs), and on Windows also **Desktop development with C++** of the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).

## Using it

1. Choose **File ▸ Add Multiplayer Server…**.
2. Give the objects that players share a **Network Object** component.
3. Call `this.app.network.connect()` in a script.
4. Save the scene, click **Start Server** next to Play, and press **Play** with two instances.

With a [Predicted Movement](docs/prediction.md), a character reacts at once for its player while the server still
decides where it is.

[The guide](docs/multiplayer.md) has everything: the component, scripts, the settings and the code of the
server, finished servers, hosting and Steam. The AI in Easel reads it too.

## Packages that build on it

Another package can bring code for the server, and variables and calls that never clash with those of the game or of other packages.
[Server code in a package](docs/server-code.md) says how to write one, and
[Inventory](https://github.com/IgnasRazanskas/easel-inventory) is an example.

## Projects from before this package

Multiplayer was a part of Easel at first. Such projects keep their scenes, scripts and server, and
Easel offers to add this package when it opens them. See
[Older projects](docs/multiplayer.md#older-projects).

## Changing it

| Folder or file                  | What is in it                                                                   |
| ------------------------------- | ------------------------------------------------------------------------------- |
| `index.js`                      | The connection of a game, and what games import from `easel-net`                |
| `network-protocol.js`           | The messages, as in `server/crates/easel-net/src/message.rs`                    |
| `game/`                         | Gives games `app.network` and the component                                     |
| `components/`                   | The fields of the component in the Inspector                                    |
| `editor/`                       | The buttons, the console, the step of Build Game and the menu item              |
| `server/`                       | The server that projects get. `gitignore` becomes `.gitignore` there            |
| `server/crates/easel-net-core/` | The world of a game and the code in it. Server code of packages uses this crate |
| `ai/`, `docs/`                  | What the AI in Easel knows about it                                             |

```sh
npm install
npm test            # The game and editor code, with a fake server and a fake Easel
npm run typecheck
cd server && cargo test --workspace
```

The game and the server have to speak the same version of the protocol: `PROTOCOL_VERSION` is in
`network-protocol.js` and in `server/crates/easel-net/src/lib.rs`.

## License

[MIT](LICENSE)

Games do not have to credit Multiplayer. Its files may be used, changed and shared as part of a game and its
server without the copyright and license notice.
