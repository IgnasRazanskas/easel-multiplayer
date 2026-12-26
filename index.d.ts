import type { AppBase, Entity, EventHandle, EventHandler, Quat, Script, Vec3 } from 'playcanvas';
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

/**
 * A script with rules, which run where everyone gets the same result: on the server, or in the game of someone
 * who plays alone. The rest of it is a normal script, and runs in every game.
 *
 * Comments say where its members belong. `@synced` above a field: only rules change it, and all games see it.
 * `@server` above a function: games call it, and it runs as a rule. `@all` and `@owner`: rules call it, and it
 * runs in all games, or in that of the player who owns the object. `@predicted` above a field: what
 * `predictedUpdate` changes and needs in the next step.
 */
export class NetworkScript extends Script {
  /**
   * Only for the code of a component that a package adds, which can have rules like a script: what the file in
   * `components/` says about it. Its constructor gets {@link ComponentArguments}, in games and for the rules.
   */
  static component?: ComponentDescription;
  /** The player who called the rule that runs now. Null in games, and if another rule called it. */
  readonly caller: NetworkPlayer | null;
}
export interface NetworkScript {
  /** A rule that runs once, when the object is there. At the start of a scene, nobody is in it yet. */
  serverStart?(): void | Promise<void>;
  /**
   * A rule that runs before each step of physics: 60 times a second, or 30 if the Game Settings say so.
   * @param dt The seconds of a step, always the same in a game: 1/60 or 1/30.
   */
  serverUpdate?(dt: number): void;
  /** A rule that runs when the object is destroyed, or when the game goes to another scene. */
  serverStop?(): void;
  /** A rule for when the object belongs to another player. 0 is nobody. */
  serverOwnerChanged?(owner: number, old: number): void;
  /**
   * A rule for when the game of somebody has the scene: they joined, or arrive after `loadScene`. Someone who
   * plays alone joins too.
   */
  playerJoined?(player: NetworkPlayer): void;
  /** A rule for when somebody left. Prefabs that they own go away after it. */
  playerLeft?(player: NetworkPlayer): void;
  /**
   * Moves a character by one step, on the server and at once in the game of its player. `dt` is how many seconds
   * that is, always the same in a game: 1/60, or 1/30 if the Game Settings say so.
   * It often runs again for the same step, so it only depends on the mover, the input, attributes and fields
   * with `@predicted`. The class says what `input` can be: `static input = { x: 0, jump: false }`.
   */
  predictedUpdate?(mover: Mover, input: object, dt: number): void;
}

/** A file in `components/` of a package. */
export interface ComponentDescription {
  /** Such as `inventory:container`. */
  readonly type: string;
  /** What it is called on entities, such as `container`. */
  readonly property: string;
  readonly fields?: readonly object[];
}

/** What the constructor of a class with a `static component` gets. */
export interface ComponentArguments<Data = Record<string, any>> {
  app: AppBase;
  entity: Entity;
  enabled?: boolean;
  /** All of its fields, with the defaults of those that were left alone. */
  data: Data;
}

/** Moves a character during `predictedUpdate`. */
export interface Mover {
  /**
   * Moves by some metres, around obstacles, over steps and along with what it stands on. Gives how far it got.
   * Call it once in each step, also with zero.
   */
  walk(delta: Vec3): Vec3;
  walk(x: number, y: number, z: number): Vec3;
  /** Whether it stood on something after the last `walk`, also that of the step before. */
  readonly isGrounded: boolean;
  /** Metres per second squared, with the Gravity Scale of the Character Controller. */
  readonly gravity: number;
  /** The direction against gravity. */
  readonly up: Vec3;
  readonly position: Vec3;
  readonly rotation: Quat;
  /** Turns it to an angle around the Y axis, in degrees. */
  turnTo(degrees: number): void;
  setRotation(rotation: Quat): void;
  setRotation(x: number, y: number, z: number, w: number): void;
  /** How hard it pushes what it walks against, in newton. 0 at the start of each step. */
  set pushForce(newton: number);
}

/** What rules give `app.network.spawn`. */
export interface SpawnOptions {
  position?: Vec3;
  rotation?: Quat;
  /** Puts it where this is, such as an attribute with an empty object. */
  at?: Entity;
  /** The player it belongs to, or its id. Default: nobody. */
  owner?: NetworkPlayer | number | null;
  /**
   * Values for the fields of its scripts with rules, by their names: `{ bullet: { damage: 5 } }`. Those of
   * components go by their types: `{ 'inventory:container': { slots: 4 } }`.
   */
  scripts?: Record<string, Record<string, unknown>>;
}

/** The network side of an entity, at `entity.network`. */
export class NetworkObject extends EventHandler {
  readonly id: number;
  /** The player it belongs to, or 0 for the server. */
  readonly owner: number;
  readonly authority: NetworkSettings['authority'];
  readonly vars: Readonly<Record<string, unknown>>;
  readonly entity: Entity;
  /** The path of the prefab that it was spawned from. Null for an object of the scene. */
  readonly prefab: string | null;
  readonly isSpawned: boolean;
  /** Whether it was created just now. False if it was there before this game heard of it. */
  readonly isNew: boolean;
  /**
   * With a `viewDistance`: whether it is too far away from this player to hear of it. An object of the scene
   * stays as it was seen last, and the entity of a prefab is destroyed.
   */
  readonly isFar: boolean;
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
  /** What its owner gave `sendInput`, or null. */
  readonly input: any;
  /** Puts it somewhere at once, so that others do not see it slide there. */
  teleport(position?: Vec3, rotation?: Quat): void;
  /** Only for rules: gives it to a player, or to nobody with null. */
  setOwner(player: NetworkPlayer | number | null): void;
}

/** What the network needs of the `game` that Easel gives a package. */
export interface NetworkGame {
  /** Of `public/game-settings.json`. */
  readonly settings: { readonly tickRate: number };
  loadPrefab(path: string): Promise<object>;
  addPrefab(
    prefab: object,
    options: { position: Vec3; prepare: (root: Entity) => void },
  ): Promise<Entity>;
  loadScene(path: string): Promise<object>;
  addScene(
    scene: object,
    options?: { prepare?: (root: Entity) => void | Promise<void> },
  ): Promise<Entity>;
  findScene(path: string): Promise<Entity> | null;
  onLoadScene(listener: (path: string) => Promise<Entity> | null): void;
  showLoading(path: string): () => void;
}

/** The connection to the server, at `app.network`. */
export class Network extends EventHandler {
  /** Only this package makes one, for `app.network`. */
  constructor(app: AppBase, game: NetworkGame);
  readonly state: 'offline' | 'connecting' | 'online';
  readonly isOnline: boolean;
  readonly isHost: boolean;
  readonly playerId: number;
  /**
   * Steps per second of physics, rules and prediction: 60 or 30. Those of the server while the game is connected,
   * and those of its Game Settings otherwise.
   */
  readonly tickRate: number;
  readonly players: ReadonlyMap<number, NetworkPlayer>;
  /** The path of the scene that the server or the rules of this game run, below `public/`. */
  readonly scene: string | null;
  /** Whether the scene of the server, or the next one of the rules, is on its way. */
  readonly isLoading: boolean;
  /** Only for rules: the players whose games still load the scene. They are not in `players` yet. */
  readonly loading: ReadonlyMap<number, NetworkPlayer>;
  /** The names of the packages that have code on the server. Empty while offline. */
  readonly serverPackages: readonly string[];
  /**
   * The time of the server, in seconds since its scene started. Lifts and doors that move by themselves go by it.
   */
  readonly time: number;
  /** Seconds that a message to the server and its answer take. */
  readonly latency: number;
  /** Seconds that other objects are shown late. Null: twice the send interval of the server. */
  interpolation: number | null;
  /** Address of the companion: that in the desktop app of the game, or else `ws://127.0.0.1:7770`. */
  companion: string;
  /**
   * The address of a friend whom the player wants to join, if Steam started the game for that. Give it to
   * {@link connect}, after which it is null, as it is otherwise.
   */
  invite: string | null;
  /**
   * Joins a server. Loads its scene, unless that is there already, and resolves when everything in it is.
   * Changes nothing if the game is on this server already, or on its way there.
   */
  connect(address?: string, options?: JoinOptions): Promise<Network>;
  /** Changes nothing if the game hosts already with the same options, other than `name` and `data`. */
  host(options?: HostOptions): Promise<HostedGame>;
  disconnect(): void;
  /**
   * Starts the rules anew without a server, for a player with this name and `data`. Without it, they start by
   * themselves if nothing connects.
   */
  playAlone(options?: JoinOptions): void;
  call(name: string, args?: unknown): boolean;
  /** The calls of a package that are not about one object. */
  scope(name: string): NetworkScope;
  find(id: number): Entity | null;
  /**
   * Only for rules: creates a prefab in all games. Its scripts start after the function that spawned it.
   * @param prefab Its path below `public/`, or an attribute of the type Entity that names a prefab.
   */
  spawn(prefab: string | Entity, options?: SpawnOptions): Entity;
  /** Only for rules: takes turns between the objects of the scene with the tag `spawn-point`. */
  nextSpawnPoint(): Entity;
  /** Only for rules: the first networked object with a name, or null. */
  findByName(name: string): Entity | null;
  /** Only for rules: all scripts with rules that have a name, such as `chair`. */
  findScripts<T extends NetworkScript = NetworkScript>(name: string): T[];
  /** Only for rules: calls `app.network.on('rpc:<name>', …)` in the game of one player. */
  tell(player: NetworkPlayer | number, name: string, args?: unknown): void;
  /** Only for rules: the same in all games. */
  broadcast(name: string, args?: unknown): void;
  /** Only for rules: removes a player, whose game shows the reason. */
  kick(player: NetworkPlayer | number, reason?: string): void;
  /**
   * Only for rules: where a player looks from, which decides what is near with a `viewDistance` in
   * `server.json`. An entity is followed. Null: the player's own object, as at the start.
   */
  setView(player: NetworkPlayer | number, from: Entity | Vec3 | null): void;
  /**
   * Only for rules: moves all players to another scene, or to the same one from its start, after this step.
   * They stay connected and keep their id, name and data. Everything else is new, also the rules. If it is
   * called more than once in a step, the last call counts. Throws if a server cannot read the scene. A game
   * that is played alone reads it after the call, and only prints what is wrong.
   * @param path Below `public/`, such as `scenes/Arena.scene.json`.
   */
  loadScene(path: string): void;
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
