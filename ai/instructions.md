Read the page `easel-net/multiplayer` before anything about multiplayer, and `easel-net/scripts` before you write rules.
Do not write your own WebSocket code or server.

- Rules decide something for everyone: who gets a chair, damage, what spawns. Write them **once**, in scripts that extend `NetworkScript`, with
  `@synced`, `@server`, `@all` and `@owner` in comments. They work alone, hosted and on a server. Never write a second version for single player.
- The tool `easel_net_add_server` adds `server/server.json`. Play then starts the server by itself, with the saved scenes. Without
  it, the game is played alone. Do not add Rust (`rust: true`) unless the user wants it: `easel-net/rust-server`.
- Give objects that all players share a `network-object` component. Use authority `owner` for the
  character of a player and `server` for the rest.
- For a character that reacts at once and cannot be cheated with, use authority `server` and
  `"movement": "easel-net/walk"`, or the function `predictedUpdate` of a `NetworkScript`. Read `easel-net/prediction` first. Never write `public/easel-net/`.
- Take input and move the camera only if `entity.network.isOwner`.
- Anyone can call a function with `@server` at any time: check in it whether the caller may do that, is close enough and not too fast.
- For a big world with many networked objects, set `"viewDistance"` in `server.json` in metres, and `"viewDistance": -1` in the `network-object` of
  what all have to know. Effects for new or destroyed objects then use `entity.network.isNew` and the event `despawn`, not `initialize` and `destroy`.
- For players behind routers, use `host({ relay: 'steam' })` and `"steamApp"` in `server.json`.
- Errors in rules are in `read_console`. The tool `easel_net_read_server` has all that the server printed, such as `console.log` of rules.
- Only **Build Game** makes the finished server; `npm run build` does not.
