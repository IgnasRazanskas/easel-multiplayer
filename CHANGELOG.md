# Changelog

## Unreleased

- Fixed: pressing Play again while other games were open restarted the server and disconnected them, so the
  new game was alone. Play no longer touches a server that runs, and the new game joins the others.
- A server that you start with **Start Server** runs until you stop it. Play only stops one that it started.
- New setting **Start Server with Play** in the menu of the arrow beside Play. It is on by default, and needs a
  newer Easel. Clicking **Stop Server** no longer keeps Play from starting the server.
