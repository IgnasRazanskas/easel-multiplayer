/** Functions of scripts with rules that run by themselves: these in games. */
export const IN_GAMES = [
  ...['initialize', 'postInitialize', 'update', 'postUpdate', 'fixedUpdate', 'swap'],
];
/** These where the rules are: on the server, or in the game of someone who plays alone. */
export const ON_SERVER = [
  ...['serverStart', 'serverUpdate', 'serverStop', 'serverOwnerChanged'],
  ...['playerJoined', 'playerLeft'],
];
