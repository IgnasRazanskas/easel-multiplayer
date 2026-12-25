export type NetworkSettings = {
  /** Who moves the object and sets its variables: the server, or the player that owns it. */
  authority: 'server' | 'owner';
  /** Name of the Rust behaviour that the server runs for it. Empty for none. */
  behaviour: string;
  syncPosition: boolean;
  syncRotation: boolean;
  syncScale: boolean;
};

export function networkSettings(data?: object): NetworkSettings;
