import type { AppBase, Entity, EventHandler, Vec3 } from 'playcanvas';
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

export type RpcTarget = 'server' | 'all' | 'others' | 'owner';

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
  set(name: string, value: unknown): boolean;
  set(vars: Record<string, unknown>): boolean;
  call(name: string, args?: unknown, to?: RpcTarget): boolean;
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
  /** The time of the server, in seconds. */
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
