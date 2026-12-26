# Multiplayer

A package for the [Easel](https://github.com/IgnasRazanskas/easel-editor) editor that lets several
players share a game. It has two parts:

- The **server** is a finished program that Easel starts by itself. It needs no graphics
  card: it reads the scenes of the game, simulates the physics with Rapier, runs the rules of the game
  and tells every game what changed.
- The **game** connects with `app.network.connect()`. Objects that all players share have the component
  **Network Object**. Rules, such as who gets a chair, are functions in normal scripts, in TypeScript or JavaScript.

The same scripts work in single player, without any server, when a player hosts, and on a dedicated server.

The server runs on a computer of its own, or in the background of one player's game, also over Steam.

## Installing it

Open **Packages** in the Project panel of Easel, choose **Add from Git…** with the address of this
repository, or **Add from Folder…** with a copy of it on your computer, then **Import** and **Allow**.
Easel asks whether it may:

| It wants to                                         | For                                               |
| --------------------------------------------------- | ------------------------------------------------- |
| Run programs on this computer                       | Downloading and running the server                |
| Change files of the project outside of `public/`    | Adding `server/`, and reading the scripts         |
| Add to Build Game                                   | Making the finished server, for Windows and Linux |
| Give the AI Code panel instructions, docs and tools | Telling the AI how to write multiplayer games     |

Nothing else has to be installed on Windows and Linux. On a Mac, the server is compiled with [Rust](https://rustup.rs).

## Using it

1. Give the objects that players share a **Network Object** component.
2. Write [rules](docs/scripts.md) for them in scripts that extend `NetworkScript`. **Play** runs them without a server.
3. Choose **File ▸ Add Multiplayer Server…**, and call `this.app.network.connect()` in a script.
4. Save the scene, and press **Play** with two instances.

With a [Predicted Movement](docs/prediction.md), a character reacts at once for its player while the server still
decides where it is.

[The guide](docs/multiplayer.md) has everything: the component, scripts, the settings of the
server, finished servers, hosting and Steam. The AI in Easel reads it too. Those who want can write [a server in Rust](docs/rust-server.md).

## Packages that build on it

Another package can bring rules for its scripts and components, whose names never clash with those of the game or of other packages.
[Rules in a package](docs/scripts.md#in-a-package) says how to write them, and
[Inventory](https://github.com/IgnasRazanskas/easel-inventory) is an example. A package can also bring [code in Rust](docs/server-code.md).

## Projects from before this package

Multiplayer was a part of Easel at first. Such projects keep their scenes, scripts and server, and
Easel offers to add this package when it opens them. See
[Older projects](docs/multiplayer.md#older-projects).

## Changing it

| Folder or file                  | What is in it                                                                    |
| ------------------------------- | -------------------------------------------------------------------------------- |
| `index.js`                      | The connection of a game, and what games import from `easel-net`                 |
| `scenes.js`                     | How a game gets to the scene of its server                                       |
| `network-protocol.js`           | The messages, as in `server/crates/easel-net/src/message.rs`                     |
| `game/`                         | Gives games `app.network` and the component                                      |
| `components/`                   | The fields of the component in the Inspector                                     |
| `editor/`                       | The buttons, the console, the step of Build Game and the menu item               |
| `rules/`                        | What runs the rules in scripts, on the server and in games that are played alone |
| `ready/`                        | The finished server and predicted movement, see [its README](ready/README.md)    |
| `server/`                       | The server in Rust that projects can get. `gitignore` becomes `.gitignore` there |
| `server/crates/easel-net-core/` | The world of a game and the code in it. Server code of packages uses this crate  |
| `ai/`, `docs/`                  | What the AI in Easel knows about it                                              |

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
