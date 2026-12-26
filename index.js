import { EventHandler, Quat, Vec3 } from 'playcanvas';
import {
  applyChanges,
  decodePacket,
  encodeMessage,
  encodeTransforms,
  PRECISION,
  PROTOCOL_VERSION,
  QUICK,
  unpackMessages,
} from './network-protocol.js';
import { networkSettings } from './network-settings.js';
import { Prediction } from './prediction.js';
import { Errors, showInPage } from './rules/errors.js';
import { LocalRules } from './rules/local.js';
import { nameOf } from './rules/marks.js';
import { Movements } from './rules/movement.js';
import { NetworkScript } from './rules/script.js';
import { unpack } from './rules/values.js';
import { isElsewhere, Scenes } from './scenes.js';

export { NetworkScript };

/** What the server listens on unless it is told otherwise. */
const SERVER_PORT = 7777;
/** The server program running next to the game, which hosts games and joins them over relays. */
const COMPANION = 'ws://127.0.0.1:7770';
/** What a desktop app that Easel made tells the game. The program is the step of editor/build-step.ts. */
const { easelApp } = globalThis;
const HOSTING = easelApp?.programs['easel-net/hosting'];
/** Objects at rest are sent this often too, in seconds, in case the last packet got lost. */
const REFRESH = 1;
/** How often an object that stopped is sent again, for the same reason. */
const REPEATS = 3;
const INPUT_INTERVAL = 1 / 30;
/** Steps per second of a game that says nothing else. */
const TICK_RATE = 60;
const PING_INTERVAL = 1;
/** Seconds that the server and the companion get to answer. */
const TIMEOUT = 10;

/** The network of an app, which `game/index.js` gives it before any script runs. */
export const initNetwork = (app) => app.network;

/** For what only the rules of a script can do. */
const onlyRules = (name) => () => {
  throw new Error(
    `Only rules can use ${name}: call it in a function with @server, or in serverStart, serverUpdate and playerJoined of a NetworkScript.`,
  );
};

const same = (a, b) => a === b || JSON.stringify(a) === JSON.stringify(b);

/** Whether a position, rotation or scale differs enough to send it. */
const differs = (a, b, enough = 0.0001) => a.some((value, i) => Math.abs(value - b[i]) > enough);

/** The names of packages, which go in front of those of their variables and calls. */
const PACKAGE_NAME = /^[a-z][a-z0-9_-]*$/;

/**
 * The calls of one package about no object, from `app.network.scope('inventory')`. The call `add` is
 * `inventory/add` for everyone else, so packages and the game can use the same names.
 */
export class NetworkScope {
  /** @param target What has the calls: the network, or one object. */
  constructor(network, target, name) {
    if (!PACKAGE_NAME.test(name)) throw new Error(`"${name}" is not the name of a package.`);
    this.network = network;
    this.target = target;
    this.package = name;
  }

  /** Whether the server of this game has code of the package. False while offline. */
  get hasServerCode() {
    return this.network.serverPackages.includes(this.package);
  }

  call(name, args, to) {
    return this.target.call(`${this.package}/${name}`, args, to);
  }

  on(event, listener, scope) {
    return this.target.on(this.eventOf(event), listener, scope);
  }

  once(event, listener, scope) {
    return this.target.once(this.eventOf(event), listener, scope);
  }

  off(event, listener, scope) {
    this.target.off(this.eventOf(event), listener, scope);
    return this;
  }

  /** `rpc:add` and `var:items` are about names of the package, and all others are the same for all. */
  eventOf(event) {
    return event.replace(/^(rpc|var):/, `$1:${this.package}/`);
  }
}

/** The calls and variables of one package on an object, from `entity.network.scope('inventory')`. */
export class NetworkObjectScope extends NetworkScope {
  /** A variable of the package. Undefined if nothing has set it. */
  get(name) {
    return this.target.vars[`${this.package}/${name}`];
  }

  /** Sets one, or several with an object. If the server has code of the package, only that can. */
  set(name, value) {
    const vars = typeof name === 'string' ? { [name]: value } : name;
    const full = Object.entries(vars).map(([key, value]) => [`${this.package}/${key}`, value]);
    return this.target.set(Object.fromEntries(full));
  }
}

/** Kept, so that scripts can ask for one in every frame. */
function scopeOf(target, name, make) {
  if (!target.scopes.has(name)) target.scopes.set(name, make());
  return target.scopes.get(name);
}

/**
 * The network side of an entity with a Network Object component, at `entity.network`.
 *
 * Events: `spawn`, `far`, `despawn`, `owner` (new, old), `vars` (changed), `var:<name>` (value, old),
 * `rpc:<name>` (args, from) and `corrected` (metres).
 */
export class NetworkObject extends EventHandler {
  /** The number that the server gave it. 0 while it only exists in this game. */
  id = 0;
  /** The player it belongs to. 0 for the server. */
  owner = 0;
  vars = {};
  /** True from when the server spawned it until it is gone, far away or the game disconnects. */
  isSpawned = false;
  /** Whether it was created just now. False if it was there before this game heard of it. */
  isNew = false;
  /** Whether the server has it, but does not say more, because it is too far away from this player. */
  isFar = false;
  /** Whether this game moves it at once, with the movement that its server runs too. */
  isPredicted = false;
  /** Whether it stands on something. Only known while it is predicted. */
  isGrounded = false;
  /** The path of the prefab that it was spawned from. Null for an object of the scene. */
  prefab = null;

  constructor(network, entity, settings) {
    super();
    this.network = network;
    this.entity = entity;
    this.settings = settings;
    this.authority = settings.authority;
    /** What says how its game predicts it. If that is a script on it, the name of that. */
    this.movement = settings.movement;
    /** What to show, the oldest first. */
    this.snapshots = [];
    this.shown = null;
    /** Variables that were set here and not sent yet. */
    this.changes = {};
    /** What the server was told that the player holds down. */
    this.sentInput = null;
    /** What the player holds down, and what was pressed since the last step of a prediction. */
    this.held = this.pressed = null;
    this.sent = null;
    this.jumped = false;
    this.wasHidden = false;
    this.scopes = new Map();
  }

  /** The variables and calls of a package on this object. */
  scope(name) {
    return scopeOf(this, name, () => new NetworkObjectScope(this.network, this, name));
  }

  /** Whether someone else decides about it: a server, or the rules of a game that is played alone. */
  get hasRules() {
    return this.isSpawned || this.isFar || this.network.rules.isActive;
  }

  /** Whether it belongs to this player. Also true offline without rules, so the same scripts work there. */
  get isOwner() {
    return !this.hasRules || (this.owner !== 0 && this.owner === this.network.playerId);
  }

  /** Whether this game decides where it is and what its variables are. */
  get hasAuthority() {
    return !this.hasRules || (this.authority === 'owner' && this.isOwner);
  }

  /** Whether it follows what the server says. Its physics body does not simulate then. */
  get isRemote() {
    return (this.isSpawned || this.isFar) && !this.hasAuthority;
  }

  /** Sets one variable, or several with an object. Only with authority. */
  set(name, value) {
    const vars = typeof name === 'string' ? { [name]: value } : name;
    const owner = this.network.packageOf(...Object.keys(vars));
    if (owner !== undefined) {
      console.warn(`Only the code of "${owner}" on the server can set its variables.`);
      return false;
    }
    if (!this.hasAuthority) {
      console.warn(
        `Only ${this.authority === 'owner' ? 'its owner' : 'the server'} can set variables of "${this.entity.name}".`,
      );
      return false;
    }
    if (this.isSpawned) Object.assign(this.changes, vars);
    this.applyVars(vars);
    return true;
  }

  /**
   * Calls the behaviour on the server, or with `to`, the scripts of `all`, `others` or the `owner`.
   * @returns {boolean} False if nobody can get it.
   */
  call(name, args = null, to = 'server') {
    const owner = to === 'server' ? undefined : this.network.packageOf(name);
    if (owner !== undefined) {
      console.warn(`Only the code of "${owner}" on the server can make its calls to games.`);
      return false;
    }
    if (this.isFar) return false;
    if (this.isSpawned) {
      this.flushVars(); // so what was set before arrives before
      return this.network.send({ t: 'rpc', id: this.id, name, args, to });
    }
    if (to === 'server') return this.network.rules.call(this, name, args);
    if (to === 'others') return false;
    this.receive(name, args, 0);
    return true;
  }

  /**
   * Tells the server what the player holds down, such as `{ x: 1, z: 0 }`. Only the newest counts, so
   * use {@link call} for what happens once.
   */
  sendInput(data) {
    if (!this.isOwner) return;
    if (this.movement) this.network.prediction.hold(this, data);
    if (!this.isSpawned) {
      this.held = data;
      return;
    }
    const { sentInput } = this;
    if (sentInput && same(sentInput.data, data)) return;
    this.sentInput = { seq: (sentInput?.seq ?? 0) + 1, data, until: this.network.now() + REFRESH };
  }

  /** What was given to {@link sendInput}. */
  get input() {
    return this.held;
  }

  setOwner = onlyRules('entity.network.setOwner');

  /**
   * Puts it somewhere at once, so that others do not see it slide there. Without a position, it is there
   * already.
   */
  teleport(position, rotation) {
    if (position) this.entity.setPosition(position);
    if (rotation) this.entity.setRotation(rotation);
    this.jumped = true;
    this.entity.physics?.teleport();
    if (!this.isSpawned) this.network.prediction.teleport(this);
  }

  // --- For the network -------------------------------------------------------------------------

  spawned({ id, owner, authority, vars, position, rotation, scale, isNew = false }) {
    const { entity } = this;
    Object.assign(this, { id, owner, vars: { ...vars }, isNew, isSpawned: true, isFar: false });
    this.authority = authority ?? this.settings.authority;
    this.changes = {};
    this.sentInput = this.held = this.pressed = this.sent = this.shown = null;
    this.snapshots = [];
    entity.setPosition(...position);
    entity.setRotation(...rotation);
    entity.setLocalScale(...scale);
    if (this.wasHidden) entity.enabled = true;
    this.wasHidden = false;
    this.updateBody();
    entity.physics?.teleport();
    this.fire('spawn');
  }

  /** The server or this game ended it. The entity can stay, if it is one of the scene. */
  despawned() {
    if (!this.isSpawned && !this.isFar) return;
    this.fire('despawn');
    Object.assign(this, { isSpawned: false, isFar: false, id: 0, owner: 0, snapshots: [] });
    this.updateBody();
  }

  /** It stays as it was seen last, if its entity does. */
  wentFar() {
    this.fire('far');
    Object.assign(this, { isSpawned: false, isFar: true, id: 0, snapshots: [] });
    this.updateBody();
  }

  hide() {
    // Its own switch. `enabled` is also false while the scene around it still loads.
    if (!this.entity._enabled) return;
    this.wasHidden = true;
    this.entity.enabled = false;
  }

  show() {
    if (this.wasHidden) this.entity.enabled = true;
    this.wasHidden = false;
  }

  changeOwner(owner) {
    const old = this.owner;
    const wasRemote = this.isRemote;
    this.owner = owner;
    this.sentInput = this.held = this.pressed = null;
    if (wasRemote !== this.isRemote) {
      this.sent = this.shown = null;
      this.changes = {};
      // Go on from here, not from where it was when it was followed last.
      this.snapshots = this.isRemote ? [{ ...this.pose(), time: this.network.renderTime }] : [];
    }
    this.updateBody();
    this.fire('owner', owner, old);
  }

  updateBody() {
    this.entity.physics?.setRemote(this.isRemote || this.isPredicted);
  }

  setPredicted(isPredicted) {
    this.isPredicted = isPredicted;
    this.isGrounded = false;
    // Without prediction, the server has to hear of it in the other way again.
    const { sentInput } = this;
    if (!isPredicted && sentInput) {
      const until = this.network.now() + REFRESH;
      this.sentInput = { ...sentInput, seq: sentInput.seq + 1, until };
    }
    this.updateBody();
  }

  applyVars(vars) {
    const changed = [];
    for (const [name, value] of Object.entries(vars)) {
      const old = this.vars[name];
      if (same(old, value)) continue;
      this.vars[name] = value;
      changed.push([name, value, old]);
    }
    if (!this.isSpawned) this.network.prediction.setLocalVars(this, vars);
    for (const [name, value, old] of changed) this.fire(`var:${name}`, value, old);
    if (changed.length > 0)
      this.fire(
        'vars',
        changed.map(([name]) => name),
      );
  }

  receive(name, args, from) {
    this.fire(`rpc:${name}`, args, from);
    this.fire('rpc', name, args, from);
  }

  flushVars() {
    if (Object.keys(this.changes).length === 0) return;
    this.network.send({ t: 'vars', id: this.id, vars: this.changes });
    this.changes = {};
  }

  flushInput(now) {
    const { sentInput } = this;
    // For a while after it changed, because one packet can get lost.
    if (!sentInput || now > sentInput.until || this.isPredicted) return;
    const { seq, data } = sentInput;
    this.network.send({ t: 'input', id: this.id, seq, data }, QUICK);
  }

  pose() {
    const { entity } = this;
    const { x, y, z } = entity.getPosition();
    const rotation = entity.getRotation();
    const scale = entity.getLocalScale();
    return {
      position: [x, y, z],
      rotation: [rotation.x, rotation.y, rotation.z, rotation.w],
      scale: [scale.x, scale.y, scale.z],
    };
  }

  /** Where it is, if others do not know that yet. Null if there is nothing to send. */
  outgoing(now) {
    if (!this.isSpawned || !this.hasAuthority) return null;
    const { syncPosition, syncRotation, syncScale } = this.settings;
    if (!syncPosition && !syncRotation && !syncScale) return null;
    const pose = this.pose();
    const { sent } = this;
    const isMoved =
      this.jumped ||
      !sent ||
      (syncPosition && differs(pose.position, sent.pose.position, this.network.precision / 2)) ||
      (syncRotation && differs(pose.rotation, sent.pose.rotation)) ||
      (syncScale && differs(pose.scale, sent.pose.scale));
    if (!isMoved && sent.repeats <= 0 && now - sent.time < REFRESH) return null;
    this.sent = { pose, time: now, repeats: isMoved ? REPEATS : sent.repeats - 1 };
    const transform = { id: this.id };
    if (syncPosition) transform.position = pose.position;
    if (syncRotation) transform.rotation = pose.rotation;
    if (syncScale) transform.scale = pose.scale;
    if (this.jumped) transform.teleport = true;
    this.jumped = false;
    return transform;
  }

  /** The server says where it was at a time. */
  addSnapshot(time, { position, rotation, scale, teleport }) {
    const { snapshots, network } = this;
    const last = snapshots.at(-1);
    if (last && time <= last.time) return; // it was overtaken on the way
    const before = last ?? this.pose();
    // Objects at rest are rarely sent, so it was still there until just before it moved.
    if (last && time - last.time > network.sendInterval * 3)
      snapshots.push({ ...last, teleport: false, time: time - network.sendInterval });
    snapshots.push({
      time,
      position: position ?? before.position,
      rotation: rotation ?? before.rotation,
      scale: scale ?? before.scale,
      teleport: teleport === true,
    });
  }

  /** Puts the entity where it was at a time, between what the server said before and after. */
  follow(time) {
    const { snapshots, entity } = this;
    while (snapshots.length > 1 && snapshots[1].time <= time) snapshots.shift();
    const [from, to] = snapshots;
    if (!from) return;
    const isBetween = to && time > from.time && !to.teleport;
    if (!isBetween) {
      if (this.shown === from) return; // at rest
      this.shown = from;
      entity.setPosition(...from.position);
      entity.setRotation(...from.rotation);
      entity.setLocalScale(...from.scale);
      if (from.teleport) entity.physics?.teleport();
      return;
    }
    this.shown = null;
    const alpha = (time - from.time) / (to.time - from.time);
    entity.setPosition(
      position.lerp(first.set(...from.position), second.set(...to.position), alpha),
    );
    entity.setRotation(
      rotation.slerp(firstTurn.set(...from.rotation), secondTurn.set(...to.rotation), alpha),
    );
    entity.setLocalScale(scale.lerp(first.set(...from.scale), second.set(...to.scale), alpha));
  }
}

// Kept, so that following many objects makes no garbage.
const first = new Vec3();
const second = new Vec3();
const position = new Vec3();
const scale = new Vec3();
const firstTurn = new Quat();
const secondTurn = new Quat();
const rotation = new Quat();

/**
 * The connection of a game to its server, at `app.network`.
 *
 * Events: `connected`, `disconnected` (reason), `playerjoin` (player), `playerleave` (player),
 * `scenechange` (path), `sceneready` (path), `spawn` (entity), `far` (entity), `despawn` (entity) and
 * `rpc:<name>` (args, from).
 */
export class Network extends EventHandler {
  /** @type {'offline' | 'connecting' | 'online'} */
  state = 'offline';
  playerId = 0;
  /** Everyone in the game, by id: `{ id, name, data }`. */
  players = new Map();
  /** The scene that the server or the rules of this game run, a path below `public/`. */
  scene = null;
  /** The names of the packages that have code on the server. Empty while offline. */
  serverPackages = [];
  /**
   * If the server only tells what is near: the ids of the objects of the scene that are not in the game
   * anymore. Otherwise null.
   */
  gone = null;
  /** Seconds that a message to the server and its answer take. */
  latency = 0;
  /** Seconds that other objects are shown late, to move smoothly. Null: twice the send interval. */
  interpolation = null;
  /** Every desktop app has a companion of its own. */
  companion = HOSTING ? `ws://127.0.0.1:${HOSTING.port}` : COMPANION;
  /**
   * The address of a friend whom the player wants to join, if Steam started the game for that. The game
   * gives it to {@link connect}, and it is null from then on.
   * @type {string | null}
   */
  invite = inviteIn(easelApp?.arguments ?? []);
  sendInterval = 1 / 20;
  /** Steps in a second of physics, rules and prediction: those of the server while there is one. */
  tickRate = TICK_RATE;
  /** How exactly the server wants to know where things are, in metres. */
  precision = PRECISION;

  /** @param game What Easel gives the package, to load and add prefabs with. */
  constructor(app, game) {
    super();
    this.app = app;
    this.game = game;
    /** What the settings of the game say, for when there is no server. */
    this.ownTickRate = game.settings?.tickRate ?? TICK_RATE;
    this.tickRate = this.ownTickRate;
    /** What the server spawned, by id, also while its prefab still loads. */
    this.records = new Map();
    /** The objects of the scene that can be spawned, by their id in the scene file. */
    this.sceneObjects = new Map();
    this.prefabs = new Map();
    /** The prefabs that still load, or wait for the scene to start. */
    this.spawning = new Set();
    this.waiting = [];
    /** Calls for scripts of a scene that did not start yet. */
    this.told = [];
    /** Packets that arrived while those before them are unpacked. Null if nothing is. */
    this.unpacking = null;
    this.connection = null;
    this.hosting = null;
    /** What {@link host} was asked for, and its result, for as long as that lasts. */
    this.hosted = null;
    this.offset = 0;
    /** Whether the server said yet what time it is, and how far it is. */
    this.isTimed = false;
    /** When the clock of the server began anew, on that of this computer. */
    this.timedSince = 0;
    /** Whether the server told everything that is in its scene. */
    this.knowsScene = false;
    this.scenes = new Scenes(this, game);
    this.prediction = new Prediction(this);
    /** What decides if this game is played alone. */
    this.rules = new LocalRules(this, game);
    this.nextSend = this.nextInput = this.nextPing = 0;
    this.scopes = new Map();
    app.on('update', this.update, this);
    app.once('destroy', () => {
      app.off('update', this.update, this);
      this.disconnect();
      this.scenes.cancel();
    });
  }

  /** The scripts that say how their characters move, which games predict. */
  get movements() {
    if (!this.scriptMovements) {
      const own = this.app.scripts.list().filter((type) => type.prototype instanceof NetworkScript);
      const errors = new Errors(showInPage, () => performance.now() / 1000);
      this.scriptMovements = new Movements(
        new Map(own.map((type) => [nameOf(type), type])),
        errors,
      );
    }
    return this.scriptMovements;
  }

  /** This computer's clock, in seconds. */
  now() {
    return performance.now() / 1000;
  }

  /** The time of the server, in seconds since its scene started. */
  get time() {
    if (this.rules.isActive) return this.rules.clock;
    return this.prediction.localTime ?? this.now() + this.offset;
  }

  /** The time at which objects of others are shown. */
  get renderTime() {
    return this.time - this.latency / 2 - (this.interpolation ?? this.sendInterval * 2);
  }

  get isOnline() {
    return this.state === 'online';
  }

  /** Whether the scene of the server, or the next one of the rules, is on its way. */
  get isLoading() {
    return this.scenes.trip !== null;
  }

  /** Whether the server runs on this computer, started by {@link host}. */
  get isHost() {
    return this.hosting !== null;
  }

  /**
   * Joins a game. Loads the scene of the server if it is not there already, and resolves when everything in it
   * is. A game that is in there or on its way stays as it is, so a script of a scene can call this each time that
   * the rules come back to its scene.
   * @param {string} [address] - `ws://` or `wss://` and a host, or the address that a relay such as
   *   Steam gave the host, for example `steam://76561197960287930`. The same code works for all.
   */
  async connect(address = defaultAddress(), options) {
    // Taken, so that a menu that is shown again later does not join once more.
    this.invite = null;
    const { connection } = this;
    if (connection?.url === this.resolve(address)) return connection.joined;
    this.disconnect();
    return this.open(address, options);
  }

  /**
   * Starts a server in the background on this computer, and joins it. It ends with
   * {@link disconnect} or the game. This needs the companion, see docs/multiplayer.md. Like {@link connect}, it
   * changes nothing if such a server runs already.
   * @returns {Promise<{ address: string, invites: string[] }>} The addresses for others.
   */
  async host({ name, data, lan = false, relay = null, scene, maxPlayers } = {}) {
    const request = { t: 'host', lan, relay, scene, maxPlayers };
    const key = JSON.stringify(request);
    if (this.hosted?.key === key) return this.hosted.result;
    this.disconnect();
    const result = this.startHosting(request, { name, data });
    if (this.hosting) this.hosted = { key, result };
    return result;
  }

  async startHosting(request, options) {
    this.prediction.stop();
    this.rules.stop();
    this.state = 'connecting';
    const control = this.openSocket(this.companion);
    control.binaryType = 'arraybuffer';
    this.hosting = control;
    try {
      const { address, invites } = await askCompanion(control, request);
      if (this.hosting !== control) throw new Error('Disconnected');
      control.onclose = () => {
        if (this.hosting === control) this.end('The server on this computer stopped.');
      };
      await this.open(address, options);
      return { address, invites };
    } catch (error) {
      if (this.hosting === control) this.disconnect();
      throw error;
    }
  }

  /**
   * Starts the game from its rules alone, without a server. That happens by itself if nothing connects, so this
   * is for giving the player a name and `data`, or for starting again.
   */
  playAlone(options) {
    this.disconnect();
    this.rules.restart(options);
  }

  /** Leaves the game. What the server spawned goes away. */
  disconnect() {
    if (this.state !== 'offline' || this.hosting) this.end('Disconnected');
  }

  /**
   * Calls the game on the server, for what is not about one object.
   * @returns {boolean} False while offline.
   */
  call(name, args = null) {
    return this.send({ t: 'rpc', id: 0, name, args, to: 'server' });
  }

  /** The calls of a package that are not about one object. */
  scope(name) {
    return scopeOf(this, name, () => new NetworkScope(this, this, name));
  }

  /** The package with code on the server that one of these names belongs to. */
  packageOf(...names) {
    const { serverPackages } = this;
    if (serverPackages.length === 0) return undefined;
    return serverPackages.find((owner) => names.some((name) => name.startsWith(`${owner}/`)));
  }

  /** A call that is about no object. That of a rule can have entities and vectors in it. */
  hear(name, args, from) {
    const entityOf = (id) => this.find(id) ?? null;
    this.fire(`rpc:${name}`, unpack(args, entityOf), from);
  }

  /** The entity that the server gave a number. */
  find(id) {
    return this.records.get(id)?.object?.entity ?? this.rules.find(id);
  }

  spawn = onlyRules('app.network.spawn');
  nextSpawnPoint = onlyRules('app.network.nextSpawnPoint');
  findByName = onlyRules('app.network.findByName');
  findScripts = onlyRules('app.network.findScripts');
  tell = onlyRules('app.network.tell');
  broadcast = onlyRules('app.network.broadcast');
  kick = onlyRules('app.network.kick');
  setView = onlyRules('app.network.setView');
  loadScene = onlyRules('app.network.loadScene');
  get loading() {
    return onlyRules('app.network.loading')();
  }

  // --- The connection --------------------------------------------------------------------------

  /** Tests replace this. */
  openSocket(url) {
    return new WebSocket(url);
  }

  open(address, { name = 'Player', data = null } = {}) {
    const joined = new Promise((resolve, reject) => {
      const url = this.resolve(address);
      const socket = this.openSocket(url);
      socket.binaryType = 'arraybuffer';
      this.prediction.stop();
      this.rules.stop();
      this.state = 'connecting';
      const connection = { socket, address, url, resolve, reject };
      this.connection = connection;
      const isCurrent = () => this.connection === connection;
      this.expectAnswer();
      socket.onopen = () => {
        if (isCurrent()) this.send({ t: 'hello', version: PROTOCOL_VERSION, name, data });
      };
      socket.onmessage = (event) => {
        if (isCurrent()) this.receive(event.data);
      };
      socket.onclose = (event) => {
        if (isCurrent()) this.end(event?.reason || `The connection to ${address} was closed.`);
      };
    });
    if (this.connection) this.connection.joined = joined;
    return joined;
  }

  /** The game and its server take the same steps, so that they come to the same result. */
  setTickRate(rate) {
    const { physics } = this.app;
    if (physics && physics.tickRate !== rate) physics.tickRate = rate;
    if (this.tickRate === rate) return;
    this.tickRate = rate;
    this.prediction.stop(); // it begins anew with the other steps
  }

  /** Until {@link gotAnswer}. How long the game itself takes to load something does not matter. */
  expectAnswer() {
    const { connection } = this;
    this.gotAnswer();
    connection.timer = setTimeout(() => {
      if (this.connection === connection) this.end(`${connection.address} did not answer.`);
    }, TIMEOUT * 1000);
  }

  gotAnswer() {
    clearTimeout(this.connection.timer);
  }

  resolve(address) {
    if (!address.includes('://')) return `ws://${address}`;
    if (/^wss?:/.test(address)) return address;
    return `${this.companion}/join?address=${encodeURIComponent(address)}`;
  }

  end(reason) {
    const { connection, hosting, state } = this;
    Object.assign(this, { connection: null, hosting: null, hosted: null });
    Object.assign(this, { state: 'offline', isTimed: false });
    this.unpacking = null;
    clearTimeout(connection?.timer);
    connection?.socket.close();
    hosting?.close();
    this.leaveScene();
    for (const object of this.sceneObjects.values()) object.show();
    this.players.clear();
    this.playerId = 0;
    this.latency = 0;
    this.scene = null;
    this.serverPackages = [];
    this.scenes.leave();
    this.setTickRate(this.ownTickRate);
    connection?.reject(new Error(reason));
    if (state === 'online') this.fire('disconnected', reason);
    this.rules.start(); // unless that led to another connection
  }

  send(message, kind) {
    return this.sendPacket(encodeMessage(message, kind));
  }

  sendPacket(packet) {
    const socket = this.connection?.socket;
    if (socket?.readyState !== 1) return false;
    socket.send(packet);
    return true;
  }

  receive(data) {
    if (this.unpacking) {
      this.unpacking.push(data);
      return;
    }
    let packet;
    try {
      packet = decodePacket(data);
    } catch (error) {
      console.error('Could not read a packet of the server:', error);
      return;
    }
    const { message, packed, time, transforms, answer } = packet;
    if (message) {
      this.handle(message);
      return;
    }
    if (packed) {
      void this.unpack(packed);
      return;
    }
    this.prediction.receive(data instanceof Uint8Array ? data : new Uint8Array(data), answer);
    for (const transform of transforms ?? []) {
      const record = this.records.get(transform.id);
      record?.keep(time, transform);
      record?.run((object) => {
        if (object.isRemote) object.addSnapshot(time, transform);
      });
    }
  }

  handle(message) {
    if (Object.hasOwn(HANDLERS, message.t)) HANDLERS[message.t](this, message);
  }

  /** What arrives meanwhile has to wait, because it can be about what is in there. */
  async unpack(packed) {
    const { connection } = this;
    const isOver = () => this.connection !== connection;
    const waiting = (this.unpacking = []);
    let messages;
    try {
      messages = await unpackMessages(packed);
    } catch (error) {
      if (!isOver()) this.end(`What the server sent cannot be read: ${error.message}`);
      return;
    }
    if (isOver()) return;
    this.unpacking = null;
    for (const message of messages) if (!isOver()) this.handle(message);
    // One of these can be packed as well, and then the rest waits for that.
    for (const data of waiting) if (!isOver()) this.receive(data);
  }

  // --- The scene -------------------------------------------------------------------------------

  /**
   * Goes to the scene that the server is in, and hears what is there.
   * @param turn The number that the server gave it.
   */
  async enterScene(path, turn) {
    const { connection } = this;
    connection.turn = turn;
    this.scene = path;
    const isCurrent = () => this.connection === connection && connection.turn === turn;
    try {
      await this.scenes.go(path, {
        canStay: this.state === 'connecting',
        enter: () =>
          new Promise((resolve) => {
            connection.entered = resolve;
            this.expectAnswer();
            this.send({ t: 'entered', turn });
          }),
        settle: async () => {
          // What is spawned from now on can come later.
          while (this.spawning.size > 0) await Promise.all([...this.spawning]);
        },
      });
    } catch (error) {
      if (!isCurrent() || isElsewhere(error)) return;
      console.error(`Could not load ${path}:`, error);
      this.end(`The scene of the server cannot be loaded: ${error.message}`);
      return;
    }
    if (!isCurrent()) return;
    this.leaveOutRest();
    if (this.state === 'online') {
      this.fire('sceneready', path);
      return;
    }
    this.state = 'online';
    this.fire('connected');
    connection.resolve(this);
  }

  /** The server goes elsewhere. Its scene is still there, and nothing that is said from now on is about it. */
  changeScene({ scene, turn, time }) {
    const { connection } = this;
    this.gotAnswer();
    this.scene = scene;
    // Until the server answered, a joining game does not know the scene before either.
    if (this.isOnline) this.fire('scenechange', scene);
    if (this.connection !== connection) return; // a script had enough
    this.leaveScene();
    this.timedSince = this.now();
    this.offset = time - this.timedSince;
    this.isTimed = false;
    this.nextPing = 0;
    void this.enterScene(scene, turn);
  }

  /** Forgets all that the server said about its scene. */
  leaveScene() {
    this.prediction.stop();
    const records = [...this.records.values()];
    this.records.clear();
    this.spawning = new Set();
    this.waiting = [];
    this.told = [];
    this.knowsScene = false;
    this.gone = null;
    for (const record of records) this.remove(record);
    for (const object of this.sceneObjects.values()) if (object.isFar) object.despawned();
  }

  // --- Objects ---------------------------------------------------------------------------------

  addObject(entity, settings) {
    const object = new NetworkObject(this, entity, settings);
    entity.network = object;
    entity.once('destroy', () => {
      const record = this.records.get(object.id);
      if (record?.object === object) this.records.delete(object.id);
      if (this.sceneObjects.get(object.sceneId) === object)
        this.sceneObjects.delete(object.sceneId);
      this.prediction.removeLocal(object);
      object.isSpawned = false;
    });
    return object;
  }

  /** For the objects of a new scene, which the server knows by their ids. */
  addSceneEntities(objects, entities, path = null) {
    this.prediction.setLocalScene(path);
    for (const { id } of objects) {
      const object = entities.get(id)?.network;
      if (!object) continue;
      object.sceneId = id;
      this.prediction.addLocal(object, { scene: id });
      this.sceneObjects.set(id, object);
      const record = [...this.records.values()].find(({ data }) => data.scene === id);
      if (record) {
        this.bind(record, object);
        this.waiting.push(record); // its scripts have not started yet
      } else if (this.knowsScene) this.leaveOut(object);
    }
  }

  addRecord(data) {
    const record = new SpawnRecord(data);
    this.records.set(data.id, record);
    this.prediction.onChange(record);
    if (data.scene) {
      const object = this.sceneObjects.get(data.scene);
      if (!object) return; // until the game loads that scene
      this.bind(record, object);
      record.replay();
      return;
    }
    const task = this.addSpawned(record)
      .catch((error) => console.error(`Could not spawn ${data.prefab}:`, error))
      .finally(() => this.spawning.delete(task));
    this.spawning.add(task);
  }

  async addSpawned(record) {
    const { data } = record;
    const loading = this.prefabs.get(data.prefab) ?? this.game.loadPrefab(data.prefab);
    this.prefabs.set(data.prefab, loading);
    let prefab;
    try {
      prefab = await loading;
    } catch (error) {
      this.prefabs.delete(data.prefab); // so the next one tries again
      throw error;
    }
    // Its scripts can look for something in the scene.
    if (this.scenes.isStarting) await this.scenes.trip.root.catch(() => undefined);
    if (record.isRemoved) return;
    const entity = await this.game.addPrefab(prefab, {
      position: new Vec3(...data.position),
      // Scripts can ask who owns the entity in `initialize`.
      prepare: (root) => {
        if (record.isRemoved) return;
        this.bind(record, root.network ?? this.addObject(root, networkSettings()));
      },
    });
    if (record.isRemoved) entity.destroy();
    else record.replay();
  }

  /** What it knew of an object, which does not get packets anymore. */
  forget(id) {
    const record = this.records.get(id);
    this.records.delete(id);
    this.prediction.remove(id);
    return record;
  }

  bind(record, object) {
    record.object = object;
    object.spawned(record.data);
    this.fire('spawn', object.entity);
  }

  /** @param isFar - The server still has it, but it is too far away. */
  remove(record, isFar = false) {
    record.isRemoved = true;
    const { object, data } = record;
    if (!object) return; // its prefab still loads
    this.take(object, isFar);
    if (!data.scene) object.entity.destroy();
  }

  /** Takes an object out of the game. One of the scene keeps its entity. */
  take(object, isFar) {
    this.fire(isFar ? 'far' : 'despawn', object.entity);
    if (isFar) object.wentFar();
    else object.despawned();
    if (!isFar && object.sceneId !== undefined) object.hide();
  }

  /** For an object of the scene that the server did not spawn. */
  leaveOut(object) {
    if (this.gone && !this.gone.has(object.sceneId)) this.take(object, true);
    else object.hide(); // the server destroyed it before this player came
  }

  /** The objects of the scene that the server did not name. */
  leaveOutRest() {
    for (const object of this.sceneObjects.values()) {
      if (!object.isSpawned && !object.isFar) this.leaveOut(object);
    }
  }

  update(dt) {
    if (this.state === 'offline') return this.prediction.updateLocal(dt);
    const now = this.now();
    for (const record of this.waiting.splice(0)) record.replay();
    if (!this.scenes.isStarting) for (const call of this.told.splice(0)) this.hear(...call);
    this.prediction.update();
    const time = this.renderTime;
    const objects = [...this.records.values()].flatMap(({ object }) => object ?? []);
    for (const object of objects) if (object.isRemote) object.follow(time);
    this.prediction.show(dt, time);
    if (now >= this.nextInput) {
      this.nextInput = now + INPUT_INTERVAL;
      for (const object of objects) object.flushInput(now);
    }
    if (now >= this.nextSend) {
      this.nextSend = now + this.sendInterval;
      for (const object of objects) object.flushVars();
      const transforms = objects.flatMap((object) => object.outgoing(now) ?? []);
      for (const packet of encodeTransforms(now, transforms, this.precision))
        this.sendPacket(packet);
    }
    if (now >= this.nextPing) {
      this.nextPing = now + PING_INTERVAL;
      this.send({ t: 'ping', time: now }, QUICK);
    }
  }

  setTime(offset) {
    const difference = offset - this.offset;
    // Small corrections are spread out, because time that jumps makes objects jerk.
    this.offset += Math.abs(difference) > 0.25 ? difference : difference * 0.1;
  }
}

/** Something the server spawned. What is said about it waits until its entity is there. */
class SpawnRecord {
  object = null;
  isRemoved = false;
  queue = [];

  constructor(data) {
    this.data = data;
    /** What was said about it since, also while it waits. */
    this.latest = { owner: data.owner };
    /**
     * Its variables as the server knows them. Scripts only get copies, and what this game sets is not in it, or
     * the next changes would not fit.
     */
    this.said = { ...structuredClone(data.vars) };
  }

  keep(time, { position, rotation }) {
    const { latest } = this;
    if (time <= latest.time) return; // it was overtaken on the way
    latest.time = time;
    if (position) latest.position = position;
    if (rotation) latest.rotation = rotation;
  }

  run(action) {
    if (this.queue) this.queue.push(action);
    else action(this.object);
  }

  replay() {
    const { queue } = this;
    this.queue = null;
    for (const action of queue ?? []) if (!this.isRemoved) action(this.object);
  }
}

/** What to do with each message of the server. Newer servers can send others, which are ignored. */
const HANDLERS = {
  welcome(network, message) {
    const { player, tickRate, sendRate, precision, scene, turn, time, players } = message;
    network.playerId = player;
    network.serverPackages = message.packages ?? [];
    network.setTickRate(tickRate);
    network.sendInterval = 1 / sendRate;
    network.precision = precision;
    network.offset = time - network.now();
    network.players = new Map(players.map((other) => [other.id, other]));
    network.gotAnswer();
    void network.enterScene(scene, turn);
  },
  scene: (network, message) => network.changeScene(message),
  reject: (network, { reason }) => network.end(reason),
  ready(network, { gone }) {
    network.gone = gone ? new Set(gone) : null;
    network.knowsScene = true;
    network.gotAnswer();
    network.connection.entered();
  },
  join(network, { player }) {
    network.players.set(player.id, player);
    network.fire('playerjoin', player);
  },
  leave(network, { player }) {
    const left = network.players.get(player);
    network.players.delete(player);
    if (left) network.fire('playerleave', left);
  },
  spawn: (network, { object }) => network.addRecord(object),
  despawn(network, { id, scene }) {
    if (scene) network.gone?.add(scene);
    const record = network.forget(id);
    if (record) return network.remove(record);
    const object = network.sceneObjects.get(scene);
    if (object?.isFar) network.take(object, false);
  },
  far(network, { id }) {
    const record = network.forget(id);
    if (record) network.remove(record, true);
  },
  owner(network, { id, owner }) {
    const record = network.records.get(id);
    if (!record || record.latest.owner === owner) return; // a game that just heard of it knows
    record.latest.owner = owner;
    network.prediction.onChange(record);
    record.run((object) => object.changeOwner(owner));
  },
  /** Moves what this game has authority over, for example to respawn its player. */
  teleport: (network, { id, position, rotation }) =>
    network.records.get(id)?.run((object) => {
      if (!object.hasAuthority) return;
      object.entity.setPosition(...position);
      object.entity.setRotation(...rotation);
      object.teleport();
    }),
  vars(network, { id, vars = {}, changes = {} }) {
    const record = network.records.get(id);
    if (!record) return;
    const { said } = record;
    Object.assign(said, vars);
    try {
      for (const [name, edits] of Object.entries(changes)) applyChanges(said[name], edits);
    } catch (error) {
      // Better none than a wrong one, which would stay wrong.
      network.end(`What the server changed cannot be read: ${error.message}`);
      return;
    }
    const names = Object.keys({ ...vars, ...changes });
    const given = structuredClone(Object.fromEntries(names.map((name) => [name, said[name]])));
    record.latest.vars = said;
    network.prediction.setVars(id, given);
    record.run((object) => {
      // What was set here since is newer, and on its way to the server.
      const newer = Object.entries(given).filter(([name]) => !(name in object.changes));
      object.applyVars(Object.fromEntries(newer));
    });
  },
  rpc(network, { id, name, args, from }) {
    const { scenes, told } = network;
    if (id === 0 && (scenes.isStarting || told.length > 0)) told.push([name, args, from]);
    else if (id === 0) network.hear(name, args, from);
    else network.records.get(id)?.run((object) => object.receive(name, args, from));
  },
  pong(network, { time, server }) {
    if (time < network.timedSince) return; // it can be about the time in the scene before
    const latency = network.now() - time;
    network.latency = network.latency ? network.latency * 0.8 + latency * 0.2 : latency;
    network.setTime(server + latency / 2 - network.now());
    network.isTimed = true;
  },
};

function defaultAddress() {
  const host = globalThis.location?.hostname || 'localhost';
  return import.meta.env.VITE_EASEL_SERVER || `ws://${host}:${SERVER_PORT}`;
}

/** What comes after `--connect`. @param {string[]} args */
function inviteIn(args) {
  const at = args.indexOf('--connect');
  return (at >= 0 && args[at + 1]) || null;
}

/** Sends the companion a request, and resolves to its answer. */
function askCompanion(socket, request) {
  return new Promise((resolve, reject) => {
    const missing = 'The companion does not run on this computer, which hosts games.';
    const timer = setTimeout(
      () => reject(new Error('The companion did not answer.')),
      TIMEOUT * 1000,
    );
    const finish = (settle, value) => {
      clearTimeout(timer);
      settle(value);
    };
    socket.onopen = () => socket.send(encodeMessage(request));
    socket.onclose = (event) => finish(reject, new Error(event?.reason || missing));
    socket.onmessage = (event) => {
      try {
        const { message } = decodePacket(event.data);
        if (message?.t === 'hosted') finish(resolve, message);
        else finish(reject, new Error(message?.reason ?? 'The companion gave no address.'));
      } catch (error) {
        finish(reject, error);
      }
    };
  });
}
