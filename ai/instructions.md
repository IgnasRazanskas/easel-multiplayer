Read the page `easel-net/multiplayer` before anything about multiplayer, and `easel-net/scripts` before you write rules.

- Rules decide something for everyone: who gets a chair, damage, what spawns. Write them **once**, in scripts that extend `NetworkScript`, with
  `@synced`, `@server`, `@all` and `@owner` in comments. They run alone too: never write a second version for single player.
- To move everyone to another scene, a rule calls `this.app.network.loadScene('scenes/Arena.scene.json')`. Never load it in each game. Only the
  players stay: spawn characters in `playerJoined`, which runs in every scene. `connect()` loads the scene of the server itself.
- The tool `easel_net_add_server` adds `server/server.json`. Play then starts the server by itself, with the saved scenes. Without
  it, the game is played alone. Do not add Rust (`rust: true`) unless the user wants it: `easel-net/rust-server`.
- Give objects that all players share a `network-object` component. Use authority `owner` for the
  character of a player and `server` for the rest.
- For a character that reacts at once and cannot be cheated with, use authority `server` and
  `"movement": "easel-net/walk"`, or the function `predictedUpdate` of a `NetworkScript`. Read `easel-net/prediction` first. Never write `public/easel-net/`.
- Take input and move the camera only if `entity.network.isOwner`.
- Anyone can call a function with `@server` at any time: check who calls, from where and how often.
- For a big world, set `"viewDistance"` in `server.json` in metres, and `"viewDistance": -1` in the `network-object` of
  what all have to know. Effects then use `entity.network.isNew` and the event `despawn`, not `initialize` and `destroy`.
- For players behind routers, use `host({ relay: 'steam' })` and `"steamApp"` in `server.json`.
- `read_console` has errors in rules, and the tool `easel_net_read_server` all that the server printed.
- Only **Build Game** makes the finished server; `npm run build` does not.
