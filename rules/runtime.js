import { Vec3 } from 'playcanvas';
import { attributeOf, fieldsOf } from './attributes.js';
import { Emitter } from './emitter.js';
import {
  explain,
  idOfPlayer,
  onlyInGames,
  RulesAsset,
  RulesEntity,
  RulesMarker,
  RulesPlace,
  RulesPrefab,
} from './entity.js';
import { Errors } from './errors.js';
import { HALF, kindOf, marksOf, nameOf, newProblems, prepare } from './marks.js';
import { Movements } from './movement.js';
import { describeParameters, pack, readArguments, unpack } from './values.js';

const APP_ONLY_IN_GAMES = {
  ...{ keyboard: 'keyboard', mouse: 'mouse', touch: 'touch screen', gamepads: 'gamepads' },
  ...{ graphicsDevice: 'screen', scene: 'screen', assets: 'assets', xr: 'headset' },
};
const idOf = (value) => (value instanceof RulesEntity ? value.id : undefined);
const isEntity = (value) => value instanceof RulesEntity;
/** Of all scenes, so that the number of an old timer never stands for a new one. */
let lastTimer = 0;

/** A name that is not there is a mistake of the one who spawns. */
function checkGiven(given, fields) {
  const wrong = Object.keys(given).find((key) => !(key in fields));
  if (wrong) throw new Error(`It was spawned with “${wrong}”, which it does not have.`);
}

/** What a script is while it runs as rules. */
class RulesHalf {
  isStopped = false;
  /** What games know of the synced fields, with the JSON of it. */
  sent = new Map();

  constructor(rules, entity, name, marks) {
    Object.assign(this, { rules, entity, name, marks });
  }

  call(script, own, to, name, args) {
    if (to === 'server') return own.apply(script, args);
    const { rules, entity } = this;
    if (entity.network.isSpawned) rules.send(entity, to, 0, `${this.name}.${name}`, args);
    return undefined;
  }

  flush(script) {
    const { sent, marks, rules, entity } = this;
    for (const name of marks.synced) {
      const value = script[name];
      const last = sent.get(name);
      if (last && last.value === value && typeof value !== 'object') continue;
      let text;
      try {
        text = JSON.stringify(pack(value, idOf));
      } catch (error) {
        rules.report(script, new Error(`“${name}” cannot be synced. ${error.message}`));
        continue;
      }
      if (last?.text !== text) rules.host.setVar(entity.id, `${this.name}.${name}`, text);
      sent.set(name, { value, text });
    }
  }
}

/**
 * Runs the rules of a game: what is marked in its scripts, `serverUpdate` and so on. The same file runs in
 * the server, and in the game of someone who plays alone. What it needs of the world comes from a host, with
 * plain numbers and texts: `host.rs` on the server, and `local.js` in games.
 *
 * The functions of the host come below “For the host”.
 */
export class Rules {
  /** @type {Map<number, RulesEntity>} */
  entities = new Map();
  /** Players by their ids, each with `id`, `name` and `data`. */
  players = new Map();
  /** Scripts with a `serverUpdate`, and those with synced fields. */
  updating = [];
  syncing = [];
  /** The next one to update in this step. */
  next = 0;
  /** The script that runs now, which errors are about. */
  current = null;
  /** What was destroyed in this step and the last. Others still hear that it no longer touches them. */
  gone = new Map();
  goneBefore = new Map();
  /** What `spawn` gave the scripts of objects that have not started, by their numbers. */
  given = new Map();
  timers = new Map();
  /** The scripts that did not end yet, once the scene does. */
  ending = null;
  /** Whether the game is in another scene, which has rules of its own. */
  isOver = false;

  /**
   * @param types - The classes of scripts with rules, by their names.
   * @param {Movements} [movements] - What the game of someone who plays alone uses already.
   */
  constructor(host, types, movements) {
    this.host = host;
    this.types = types;
    this.errors = new Errors(
      (text, error) => host.error(text, error),
      () => host.now() / 1000,
    );
    this.movements = movements ?? new Movements(types, this.errors);
    this.app = new Emitter(this);
    this.app.network = this.network();
    this.app.physics = { raycast: (...args) => this.raycast(...args) };
    for (const [name, what] of Object.entries(APP_ONLY_IN_GAMES)) {
      explain(this.app, [name], () => onlyInGames('this.app', name, what));
    }
    explain(
      this.app,
      ['root'],
      () =>
        'Rules cannot use this.app.root. Attributes of the type Entity name objects, and this.app.network.findByName finds networked ones.',
    );
  }

  // --- For scripts -----------------------------------------------------------------------------

  /** `this.app.network` of rules. */
  network() {
    const { host, players } = this;
    const all = () => [...this.entities.values()];
    const network = {
      players,
      spawn: (prefab, options) => this.spawn(prefab, options),
      nextSpawnPoint: () => new RulesMarker(host, JSON.parse(host.nextSpawnPoint())),
      find: (id) => {
        const entity = this.entity(id);
        return entity?.network.isSpawned ? entity : null;
      },
      findByName: (name) => all().find((entity) => entity.name === name) ?? null,
      findScripts: (name) =>
        all().flatMap(({ scripts }) => scripts.filter((script) => script[HALF].name === name)),
      tell: (player, name, args) => this.send(null, 'player', idOfPlayer(player), name, args),
      broadcast: (name, args) => this.send(null, 'all', 0, name, args),
      kick: (player, reason = 'You were removed from the game.') =>
        host.kick(idOfPlayer(player), String(reason)),
      setView: (player, from) => this.setView(idOfPlayer(player), from),
      loadScene: (path) => this.loadScene(path),
    };
    const define = (name, get) => Object.defineProperty(network, name, { enumerable: true, get });
    define('time', () => host.time());
    define('scene', () => host.scene());
    define('loading', () => new Map(JSON.parse(host.loading()).map((one) => [one.id, one])));
    explain(
      network,
      ['connect', 'host', 'disconnect', 'call', 'scope', 'playerId', 'isOnline', 'isHost'],
      (name) => `Rules cannot use this.app.network.${name}, which is for games.`,
    );
    return network;
  }

  /**
   * Its scripts start after the function that runs now.
   * @param {string | { prefab: string }} prefab - A path, or an attribute that names a prefab.
   * @param options.at - An entity or a marker to put it at, in place of `position` and `rotation`.
   * @param options.scripts - Values for the fields of its scripts, by their names. Those of components of
   *   packages go by their types.
   */
  spawn(prefab, { at, position, rotation, owner, scripts } = {}) {
    const path = typeof prefab === 'string' ? prefab : prefab?.prefab;
    if (typeof path !== 'string') {
      throw new Error('spawn needs a prefab: an attribute that is set, or a path below public/.');
    }
    const { x, y, z } = position ?? at?.getPosition() ?? Vec3.ZERO;
    const none = { x: 0, y: 0, z: 0, w: 0 };
    const { x: rx, y: ry, z: rz, w } = rotation ?? at?.getRotation() ?? none;
    if (!Number.isFinite(x + y + z + rx + ry + rz + w)) {
      throw new Error('The position and rotation of spawn have to be numbers.');
    }
    const id = this.host.spawn(path, x, y, z, rx, ry, rz, w, idOfPlayer(owner));
    if (scripts) this.given.set(id, scripts);
    const entity = this.entity(id);
    entity.starts([...this.types.values()].flatMap(({ component }) => component ?? []));
    return entity;
  }

  /** Everyone goes there after this step. Until then, the last call counts. */
  loadScene(path) {
    if (typeof path !== 'string' || !path.endsWith('.scene.json')) {
      throw new Error(
        'loadScene needs the path of a scene below public/, such as "scenes/Arena.scene.json".',
      );
    }
    // A script that ends with the scene does not decide what comes next.
    if (!this.ending) this.host.loadScene(path);
  }

  raycast(origin, direction, distance = 1e6, exclude = null) {
    const { x, y, z } = origin;
    const { x: dx, y: dy, z: dz } = direction;
    if (!this.host.raycast(x, y, z, dx, dy, dz, Math.min(distance, 1e6), exclude?.id ?? 0)) {
      return null;
    }
    const n = this.host.numbers;
    const hit = {
      distance: n[1],
      point: new Vec3(n[2], n[3], n[4]),
      normal: new Vec3(n[5], n[6], n[7]),
    };
    return { entity: n[0] ? this.entity(n[0]) : null, ...hit };
  }

  /** @param from - An entity, a place, or nothing for the player's own object. */
  setView(player, from) {
    if (from === null || from === undefined) return this.host.setView(player, 'own', 0, 0, 0, 0);
    if (from instanceof RulesEntity) return this.host.setView(player, 'object', from.id, 0, 0, 0);
    const { x, y, z } = from instanceof RulesPlace ? from.getPosition() : from;
    if (Number.isFinite(x + y + z)) return this.host.setView(player, 'place', 0, x, y, z);
    throw new Error(
      'setView needs an entity, a position, or null for the own object of the player.',
    );
  }

  send(entity, to, player, name, args) {
    // What was set before has to arrive before.
    for (const script of entity?.scripts ?? []) script[HALF].flush(script);
    const text = JSON.stringify(pack(args ?? null, idOf));
    this.host.send(entity?.id ?? 0, to, player, name, text);
  }

  /** For servers, which have no timers. They go by the time of the game. */
  setTimer(action, milliseconds = 0, args = [], every = null) {
    const id = ++lastTimer;
    const at = this.host.time() + Math.max(0, Number(milliseconds) || 0) / 1000;
    this.timers.set(id, { action, args, at, every, script: this.current });
    return id;
  }

  clearTimer(id) {
    this.timers.delete(id);
  }

  // --- For the host ----------------------------------------------------------------------------

  /** The scene is there. Scripts can use those of other objects as soon as they start. */
  start() {
    for (const type of this.types.values()) this.explainProblems(type);
    for (const id of JSON.parse(this.host.objects())) {
      const entity = this.entity(id);
      if (!entity.isStarting) this.create(entity);
    }
  }

  /**
   * The scene is about to go. The next one gets rules of its own, and only what is at the top of files stays.
   * Goes on with the other scripts if one had to be stopped.
   */
  stop() {
    this.ending ??= [...this.entities.values()].flatMap(({ scripts }) => scripts);
    while (this.ending.length > 0) {
      const script = this.ending.shift();
      this.run(script, 'serverStop');
      script[HALF].flush(script);
    }
    this.isOver = true;
    // Something at the top of a file can still have them.
    for (const entity of this.entities.values()) entity.end([...entity.readPose()].slice(0, 10));
    for (const all of [this.entities, this.players, this.timers, this.given]) all.clear();
    [this.updating, this.syncing] = [[], []];
    const { network, physics } = this.app;
    const no = ['spawn', 'nextSpawnPoint', 'tell', 'broadcast', 'kick', 'setView', 'loadScene'];
    for (const [target, name] of [...no.map((name) => [network, name]), [physics, 'raycast']]) {
      target[name] = () => {
        throw new Error(
          `The scene of this script is over, so it cannot use ${name}. End what still runs, such as its timers, in serverStop.`,
        );
      };
    }
  }

  explainProblems(type) {
    for (const problem of newProblems(type)) {
      const name = nameOf(type);
      this.host.error(`The ${kindOf(name)} “${name}”: ${problem}`);
    }
  }

  /** @returns {RulesEntity | null} */
  entity(id) {
    let entity = this.entities.get(id);
    if (entity) return entity;
    const about = this.host.describe(id);
    if (about === undefined) return this.gone.get(id) ?? this.goneBefore.get(id) ?? null;
    const data = JSON.parse(about);
    entity = new RulesEntity(this, id, data);
    entity.waiting = data.scripts ?? [];
    this.entities.set(id, entity);
    return entity;
  }

  spawned(id) {
    const entity = this.entity(id);
    if (!entity) return;
    this.create(entity);
    for (const script of [...entity.scripts]) {
      this.run(script, 'serverStart');
      script[HALF].flush(script);
    }
  }

  /** Makes its scripts, which do not run yet. */
  create(entity) {
    const { waiting } = entity;
    if (!waiting) return;
    entity.waiting = null;
    entity.created();
    const given = this.given.get(entity.id) ?? {};
    this.given.delete(entity.id);
    for (const { name, attributes, fields } of waiting) {
      const type = this.types.get(name);
      if (type) this.add(entity, name, type, attributes ?? {}, fields ?? {}, given[name]);
      else if (kindOf(name) === 'script')
        entity.explainScript(
          name,
          `The script “${name}” on “${entity.name}” only runs in games. Rules can use scripts that extend NetworkScript.`,
        );
    }
    // Of one that had an error, the console knows already.
    const isThere = (name) => this.types.has(name) && waiting.some((one) => one.name === name);
    const missing = Object.keys(given).find((name) => !isThere(name));
    if (missing) {
      this.host.error(
        `“${entity.name}” was spawned with values for the ${kindOf(missing)} “${missing}”, which it does not have.`,
      );
    }
  }

  add(entity, name, type, attributes, fields, given = {}) {
    const { component } = type;
    const half = new RulesHalf(this, entity, name, marksOf(type));
    const script = this.guard({ [HALF]: half, entity }, () => {
      prepare(type);
      const named = {
        entity: (id) => this.named(entity, id),
        asset: (file) => new RulesAsset(file),
      };
      const about = { app: this.app, entity, enabled: true };
      if (component) {
        const data = fieldsOf(component.fields ?? [], attributes, named);
        checkGiven(given, data);
        return new type({ ...about, data: { ...data, ...given } });
      }
      const script = new type(about);
      this.connectState(script, half);
      for (const [key, field] of Object.entries(fields)) {
        const value = attributes[key] ?? field.default;
        const isKept = half.marks.predicted.includes(key); // Rust has it already
        if (value !== undefined && !isKept) script[key] = attributeOf(field, value, named);
      }
      checkGiven(given, script);
      return Object.assign(script, given);
    });
    if (!script) return;
    script[HALF] = half;
    script.caller = null;
    entity.addScript(name, script, component?.property);
    if (typeof script.serverUpdate === 'function') this.updating.push(script);
    if (half.marks.synced.length > 0) this.syncing.push(script);
  }

  /** Lets rules use the fields with `@predicted`, which Rust keeps for its steps. */
  connectState(script, { entity, name, marks }) {
    const { host, movements } = this;
    const read = () => JSON.parse(host.movementState(entity.id, name) ?? 'null');
    // Until its steps begin, or for an object without a Character Controller.
    const first = Object.fromEntries(marks.predicted.map((key) => [key, script[key]]));
    for (const key of marks.predicted) {
      Object.defineProperty(script, key, {
        ...{ configurable: true, enumerable: true },
        get() {
          const state = read();
          return state ? movements.stateOf(name, key, state) : first[key];
        },
        set(next) {
          const state = read() ?? movements.numbersOf(name, first);
          movements.putState(name, key, next, state);
          first[key] = next;
          host.setMovementState(entity.id, JSON.stringify(state));
        },
      });
    }
  }

  /** What an attribute with the id of an object, or the path of a prefab, stands for. */
  named(entity, value) {
    if (typeof value !== 'string' || value === '') return null;
    if (value.endsWith('.prefab.json')) return new RulesPrefab(value);
    const id = this.host.sceneObject(entity.id, value);
    if (id) return this.entity(id);
    const place = this.host.place(entity.id, value);
    if (place === undefined) return null;
    const about = JSON.parse(place);
    return new RulesMarker(this.host, about, about.inside ? this.entity(about.inside) : null);
  }

  /** @param last - Where it was: position, rotation and scale. */
  despawned(id, ...last) {
    const entity = this.entities.get(id);
    if (!entity) return;
    entity.end(last);
    this.entities.delete(id);
    this.gone.set(id, entity);
    for (const script of entity.scripts) this.run(script, 'serverStop');
    const isOther = (script) => script.entity !== entity;
    // Those before the next one to update move, if it runs now.
    this.next -= this.updating.slice(0, this.next).filter((script) => !isOther(script)).length;
    this.updating = this.updating.filter(isOther);
    this.syncing = this.syncing.filter(isOther);
    for (const [timer, { script }] of this.timers) {
      if (script?.entity === entity) this.timers.delete(timer);
    }
  }

  tick(dt) {
    this.next = 0;
    this.goneBefore = this.gone;
    this.gone = new Map();
    this.runTimers();
    this.goOn(dt);
  }

  runTimers() {
    const now = this.host.time();
    for (const [id, timer] of [...this.timers]) {
      if (timer.at > now || !this.timers.has(id)) continue;
      if (timer.every === null) this.timers.delete(id);
      else timer.at = now + Math.max(0, Number(timer.every) || 0) / 1000;
      this.guard(timer.script, () => timer.action(...timer.args));
    }
  }

  /** The rest of a step, also after a script that had to be stopped. */
  goOn(dt) {
    while (this.next < this.updating.length) {
      const script = this.updating[this.next++];
      if (script[HALF].isStopped) continue;
      this.current = script;
      try {
        script.serverUpdate(dt);
      } catch (error) {
        this.report(script, error);
      }
    }
    this.current = null;
  }

  flush() {
    for (const script of this.syncing) script[HALF].flush(script);
  }

  ownerChanged(id, owner, old) {
    const entity = this.entities.get(id);
    if (!entity) return;
    entity.network.owner = owner;
    for (const script of [...entity.scripts]) this.run(script, 'serverOwnerChanged', owner, old);
  }

  touched(id, otherId, started, isTrigger) {
    const entity = this.entities.get(id);
    if (!entity) return;
    const other = otherId ? this.entity(otherId) : null;
    entity.fire(`${isTrigger ? 'trigger' : 'collision'}${started ? 'start' : 'end'}`, other);
  }

  joined(about) {
    const player = JSON.parse(about);
    this.players.set(player.id, player);
    this.everywhere('playerJoined', player);
  }

  left(id) {
    const player = this.players.get(id);
    this.players.delete(id);
    if (player) this.everywhere('playerLeft', player);
  }

  everywhere(name, ...args) {
    for (const entity of [...this.entities.values()]) {
      for (const script of [...entity.scripts]) this.run(script, name, ...args);
    }
  }

  /** The game of a player calls something. It can be a modified one, so nothing of it is trusted. */
  called(id, fullName, text, from) {
    const refuse = (why) => {
      const who = this.players.get(from)?.name ?? from;
      this.errors.print(`A call of ${fullName.slice(0, 80)} by “${who}” did nothing: ${why}.`);
    };
    const [name, call] = fullName.split('.');
    const entity = this.entities.get(id);
    if (!entity) return undefined; // it was destroyed while the call was on its way
    const script = entity.scripts.find((item) => item[HALF].name === name);
    const about = script?.[HALF].marks.calls.get(call);
    if (about?.to !== 'server') return refuse(`“${entity.name}” has no such rule`);
    if (typeof script[call] !== 'function') return refuse('it is no function');
    const { owner } = entity.network;
    if (owner !== 0 && owner !== from && !about.isForAnyone) {
      return refuse(
        `“${entity.name}” belongs to another player, and it does not have “@server anyone”`,
      );
    }
    const args = unpack(JSON.parse(text) ?? [], (other) => this.entities.get(other) ?? null);
    const read = readArguments(args, about.parameters, isEntity);
    if (!read) return refuse(`it takes (${describeParameters(about.parameters)})`);
    const before = script.caller;
    script.caller = this.players.get(from) ?? null;
    this.run(script, call, ...read);
    script.caller = before;
    return undefined;
  }

  // --- Errors ----------------------------------------------------------------------------------

  run(script, name, ...args) {
    if (typeof script[name] !== 'function') return undefined;
    return this.guard(script, () => script[name](...args));
  }

  guard(script, action) {
    if (script?.[HALF].isStopped) return undefined;
    const before = this.current;
    this.current = script;
    try {
      const result = action();
      // Of an asynchronous function.
      if (typeof result?.catch === 'function') result.catch((error) => this.report(script, error));
      return result;
    } catch (error) {
      this.report(script, error);
      return undefined;
    } finally {
      this.current = before;
    }
  }

  nameOf(script) {
    if (!script) return 'A script';
    const { name } = script[HALF];
    return `The ${kindOf(name)} “${name}” on “${script.entity.name}”`;
  }

  report(script, error) {
    this.errors.report(this.nameOf(script), error);
  }

  /** The host had to stop a script, which does not run again. Gives its name. */
  interrupted() {
    const { current } = this;
    this.current = null;
    if (current) current[HALF].isStopped = true;
    return this.nameOf(current);
  }
}
