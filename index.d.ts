import type { AppBase, Entity, EventHandle, EventHandler, Vec3 } from 'playcanvas';
import type { NetworkSettings } from './network-settings.js';

export interface NetworkPlayer {
  id: number;
  name: string;
  /** What the player gave `connect` or `host` as `data`. */
  data: unknown;
}

export interface JoinOptions {
  /** Default: `"Player"`. */
  name?: string;
  /** Anything that can be JSON, such as the chosen character. The server and all players get it. */
  data?: unknown;
}

export interface HostOptions extends JoinOptions {
  /** Lets others on the network join by address. */
  lan?: boolean;
  /** Also lets others join over a relay that the server was built with, such as `"steam"`. */
  relay?: string | null;
  /** The scene, below `public/`. Default: the one in `server.json`. */
  scene?: string;
  maxPlayers?: number;
}

export interface HostedGame {
  /** Where this game joined. */
  address: string;
  /** What others give `connect`. */
  invites: string[];
}

type Listener = Parameters<EventHandler['on']>[1];

export type RpcTarget = 'server' | 'all' | 'others' | 'owner';

/**
 * The calls of one package, from `app.network.scope('inventory')`. Its names have the package in front for
 * everyone else, `inventory/add`, so packages and the game can use the same ones.
 */
export class NetworkScope {
  /** The name of the package. */
  readonly package: string;
  /** Whether the server of this game has code of the package. False while offline. */
  readonly hasServerCode: boolean;
  /** Calls the code of the package on the server. */
  call(name: string, args?: unknown): boolean;
  /**
   * Listens to calls with `rpc:<name>` and to variables with `var:<name>`, both without the package in
   * front. All other events, such as `spawn`, are those of the network or object.
   */
  on(event: string, listener: Listener, scope?: unknown): EventHandle;
  once(event: string, listener: Listener, scope?: unknown): EventHandle;
  off(event: string, listener?: Listener, scope?: unknown): this;
}

/** The calls and variables of one package on an object, from `entity.network.scope('inventory')`. */
export class NetworkObjectScope extends NetworkScope {
  /** A variable of the package. Undefined if nothing has set it. */
  get(name: string): unknown;
  /** Sets variables of the package. If the server has code of the package, only that can. */
  set(name: string, value: unknown): boolean;
  set(vars: Record<string, unknown>): boolean;
  override call(name: string, args?: unknown, to?: RpcTarget): boolean;
}

/** The network side of an entity, at `entity.network`. */
export class NetworkObject extends EventHandler {
  readonly id: number;
  /** The player it belongs to, or 0 for the server. */
  readonly owner: number;
  readonly authority: NetworkSettings['authority'];
  readonly vars: Readonly<Record<string, unknown>>;
  readonly entity: Entity;
  readonly isSpawned: boolean;
  /** Whether it belongs to this player. Also true offline. */
  readonly isOwner: boolean;
  /** Whether this game decides where it is and what its variables are. Also true offline. */
  readonly hasAuthority: boolean;
  readonly isRemote: boolean;
  /**
   * Whether this game moves it at once, with the movement that its server runs too. Its "Predicted
   * Movement" says which. The server corrects it, which fires `corrected` with metres.
   */
  readonly isPredicted: boolean;
  /** Whether it stands on something. Only known while it is predicted. */
  readonly isGrounded: boolean;
  set(name: string, value: unknown): boolean;
  set(vars: Record<string, unknown>): boolean;
  call(name: string, args?: unknown, to?: RpcTarget): boolean;
  /** The variables and calls of a package on this object. */
  scope(name: string): NetworkObjectScope;
  /** What the player holds down, such as `{ x: 1, z: 0 }`. Predicted characters get it offline too. */
  sendInput(data: unknown): void;
  teleport(): void;
}

/** What the network needs of the `game` that Easel gives a package. */
export interface NetworkGame {
  loadPrefab(path: string): Promise<object>;
  addPrefab(
    prefab: object,
    options: { position: Vec3; prepare: (root: Entity) => void },
  ): Promise<Entity>;
}

/** The connection to the server, at `app.network`. */
export class Network extends EventHandler {
  /** Only this package makes one, for `app.network`. */
  constructor(app: AppBase, game: NetworkGame);
  readonly state: 'offline' | 'connecting' | 'online';
  readonly isOnline: boolean;
  readonly isHost: boolean;
  readonly playerId: number;
  readonly players: ReadonlyMap<number, NetworkPlayer>;
  readonly scene: string | null;
  /** The names of the packages that have code on the server. Empty while offline. */
  readonly serverPackages: readonly string[];
  /** The time of the server, in seconds. Lifts and doors that move by themselves go by it. */
  readonly time: number;
  /** Seconds that a message to the server and its answer take. */
  readonly latency: number;
  /** Seconds that other objects are shown late. Null: twice the send interval of the server. */
  interpolation: number | null;
  /** Address of the companion. Default: `ws://127.0.0.1:7770`. */
  companion: string;
  connect(address?: string, options?: JoinOptions): Promise<Network>;
  host(options?: HostOptions): Promise<HostedGame>;
  disconnect(): void;
  call(name: string, args?: unknown): boolean;
  /** The calls of a package that are not about one object. */
  scope(name: string): NetworkScope;
  find(id: number): Entity | null;
  /** Tests replace this. */
  openSocket(url: string): WebSocket;
  /** This computer's clock, in seconds. Tests replace this. */
  now(): number;
}

/** The same as `app.network`. For games from when this was a part of Easel. */
export function initNetwork(app: AppBase): Network;

declare module 'playcanvas' {
  interface Entity {
    network?: NetworkObject;
  }
  interface AppBase {
    network: Network;
  }
}
