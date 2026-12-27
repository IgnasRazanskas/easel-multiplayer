Read the page `easel-net/multiplayer` before work on multiplayer, and `easel-net/scripts` before rules.

- Rules decide something for everyone: who gets a chair, damage, what spawns. Write them **once**, in scripts that extend `NetworkScript`, with
  `@synced`, `@server`, `@all` and `@owner` in comments. They run alone too: never write a second version for single player.
- To move everyone to another scene, a rule calls `this.app.network.loadScene('scenes/Arena.scene.json')`, never each game. Only the
  players stay: spawn characters in `playerJoined`, which runs in every scene. `connect()` loads the scene itself.
- The tool `easel_net_add_server` adds `server/server.json`. Without it, players are alone. Play starts the server with the saved files,
  but not anew while games are open: close them after a change. Add Rust (`rust: true`) only if the user wants it:
  `easel-net/rust-server`.
- What all players share needs a `network-object`: authority `owner` for the character of a player, `server` for the rest.
- For characters that react at once and cannot cheat, use authority `server` and
  `"movement": "easel-net/walk"`, or `predictedUpdate` of a `NetworkScript`. Read `easel-net/prediction` first. Never write `public/easel-net/`.
- Take input and move the camera only if `entity.network.isOwner`.
- Rules use `dt`, never `1 / 60`: `tickRate` in `public/game-settings.json` can be 30.
- Anyone can call a function with `@server` at any time: check who calls, from where and how often.
- For a big world, set `"viewDistance"` in `server.json` in metres, and `"viewDistance": -1` in the `network-object` of
  what all have to know. Effects then use `entity.network.isNew` and the event `despawn`, not `initialize` and `destroy`.
- For players behind routers: `host({ relay: 'steam' })` and `"steamApp"` in `server.json`.
- `read_console` has errors in rules, `easel_net_read_server` all that the server printed.
- Only **Build Game** makes the finished server, not `npm run build`.
