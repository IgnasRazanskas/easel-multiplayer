export type NetworkSettings = {
  /** Who moves the object and sets its variables: the server, or the player that owns it. */
  authority: 'server' | 'owner';
  /** Name of the Rust behaviour that the server runs for it. Empty for none. */
  behaviour: string;
  /** Name of the movement in Rust that the server and the game of its owner run. Empty for none. */
  movement: string;
  syncPosition: boolean;
  syncRotation: boolean;
  syncScale: boolean;
  /** Up to how many metres players hear of it. 0 for `viewDistance` in `server.json`, -1 for everywhere. */
  viewDistance: number;
};

export function networkSettings(data?: object): NetworkSettings;
