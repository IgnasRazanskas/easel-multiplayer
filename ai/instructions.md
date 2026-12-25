Read the page `easel-net/multiplayer` before anything about multiplayer. Do not write your own WebSocket
code or server.

- The tool `easel_net_add_server` adds a Rust server in `server/`. The rules and the code of objects go in
  `server/src/main.rs` and new modules next to it; leave `server/crates/` alone. Other packages have code there
  too, so look at their docs before you write what they do already. To write such a package, read
  `easel-net/server-code`.
- Give objects that all players share a `network-object` component. Use authority `owner` for the
  character of a player and `server` for the rest, and decide what matters, such as damage, on the server.
- For a character that reacts at once and cannot be cheated with, use authority `server` and a Predicted Movement
  (`"movement": "easel-net/walk"`), and only `sendInput` in the script. Read `easel-net/prediction` first. Movement of
  its own is Rust in `server/movement/`, never a second time in JavaScript. Lifts and doors that such characters touch
  are paths there, not scripts or behaviours. Do not write or commit `public/easel-net/`: Play and builds make it.
- In scripts, take input and move the camera only if `entity.network.isOwner`. State goes in variables,
  and what happens once in calls. Names with that of a package in front, such as `inventory/slots`, belong
  to that package. Never trust the arguments of a call on the server.
- For players behind routers, use `host({ relay: 'steam' })` and `connect('steam://…')`. Nothing else
  changes for Steam, so do not write code of your own for it.
- `play` does not start the server, but restarts one that the user started, with the code and saved scenes
  of now. Check the code with `cargo check` in `server/`. If it is not started, tell the user to click
  **Start Server** next to Play. It needs Rust, which you do not install without asking. `read_console`
  lacks what the server prints; the user sees that in the **Server Console** panel and in the console of
  the Play window.
- Only **Build Game** also makes the finished server, for Windows and Linux; `npm run build` does not.
