import { Quat, Vec3 } from 'playcanvas';
import { Emitter } from './emitter.js';

/** What entities have in games, and servers do not, with what that is. */
const ONLY_IN_GAMES = {
  ...{ camera: 'cameras', light: 'lights', render: 'meshes', model: 'meshes', anim: 'animations' },
  ...{
    animation: 'animations',
    sound: 'sounds',
    audiolistener: 'sounds',
    particlesystem: 'particles',
  },
  ...{ sprite: 'sprites', element: 'UI', screen: 'UI', button: 'UI', layoutgroup: 'UI' },
  ...{ scrollview: 'UI', scrollbar: 'UI', layoutchild: 'UI', gsplat: 'splats' },
};
/** What only the entities of games have, although servers could. */
const NOT_THERE = [
  ...['parent', 'children', 'root', 'tags', 'addChild', 'removeChild', 'reparent', 'clone'],
  ...['find', 'findByName', 'findByTag', 'findByPath', 'findOne', 'findComponent', 'findScript'],
  ...['addComponent', 'removeComponent', 'getLocalPosition', 'setLocalPosition', 'translateLocal'],
  ...['getLocalRotation', 'setLocalRotation', 'getLocalEulerAngles', 'setLocalEulerAngles'],
  ...['rotateLocal', 'getWorldTransform', 'getLocalTransform', 'rigidbody', 'collision', 'lookAt'],
];

/** Lets the names say what is wrong, instead of being undefined. */
export function explain(target, names, messageOf) {
  for (const name of names) {
    Object.defineProperty(target, name, {
      configurable: true,
      get() {
        throw new Error(messageOf(name));
      },
    });
  }
}

export const onlyInGames = (where, name, what) =>
  `Rules cannot use ${where}.${name}, because servers have no ${what}. Use it in a function with @all or @owner, or in <field>Changed of a synced field, which run in games.`;

const isVector = (value) => typeof value === 'object' && value !== null;

/** One wrong number would spread through the physics of everything it touches. */
function check(what, x, y, z, w = 0) {
  if (Number.isFinite(x + y + z + w)) return;
  throw new Error(`${what} needs numbers, but got ${[x, y, z].map(String).join(', ')}.`);
}

/** Something with a place in the world: an entity, or an object that only marks where something is. */
export class RulesPlace {
  constructor(host, name) {
    this.host = host;
    this.name = name;
  }

  /** Fills `host.numbers` with its position, rotation and scale. */
  readPose() {
    this.host.pose(this.id);
    return this.host.numbers;
  }

  getPosition() {
    const numbers = this.readPose();
    return new Vec3(numbers[0], numbers[1], numbers[2]);
  }

  getRotation() {
    const numbers = this.readPose();
    return new Quat(numbers[3], numbers[4], numbers[5], numbers[6]);
  }

  getEulerAngles() {
    return this.getRotation().getEulerAngles();
  }

  get forward() {
    return this.getRotation().transformVector(Vec3.FORWARD);
  }

  get right() {
    return this.getRotation().transformVector(Vec3.RIGHT);
  }

  get up() {
    return this.getRotation().transformVector(Vec3.UP);
  }
}

/** An object of the scene or a prefab that is not networked. Rules see where it is. */
export class RulesMarker extends RulesPlace {
  #about;
  #inside;

  /** @param inside - The entity that it moves with. Its place is relative to that one then. */
  constructor(host, about, inside) {
    super(host, about.name);
    this.#about = about;
    this.#inside = inside;
  }

  getPosition() {
    const position = new Vec3(...this.#about.position);
    if (!this.#inside) return position;
    const turned = this.#inside.getRotation().transformVector(position);
    return turned.add(this.#inside.getPosition());
  }

  getRotation() {
    const rotation = new Quat(...this.#about.rotation);
    return this.#inside ? this.#inside.getRotation().mul(rotation) : rotation;
  }
}
for (const name of [
  ...['setPosition', 'setRotation', 'setEulerAngles', 'setLocalScale', 'translate', 'rotate'],
  ...['destroy', 'physics', 'network', 'script'],
]) {
  explain(
    RulesMarker.prototype,
    [name],
    () =>
      `Rules cannot use “${name}” of an object without a Network Object component. They only see its name and where it is.`,
  );
}

/** A prefab in an attribute. Rules give it to `network.spawn`. */
export class RulesPrefab {
  constructor(path) {
    this.prefab = path;
    this.name = path.split('/').pop().replace('.prefab.json', '');
  }

  instantiate() {
    throw new Error('Rules spawn a prefab with this.app.network.spawn(prefab, { position }).');
  }
}

/** An asset in an attribute, which rules only know the file of. That is its name in games too. */
export class RulesAsset {
  constructor(path) {
    this.file = this.name = path;
  }
}
explain(RulesAsset.prototype, ['resource', 'resources', 'ready', 'getFileUrl'], (name) =>
  onlyInGames('an asset', name, 'assets'),
);

class RulesCharacter {
  #entity;

  constructor(entity) {
    this.#entity = entity;
  }

  move({ x, y, z }) {
    check('character.move', x, y, z);
    this.#entity.host.moveCharacter(this.#entity.id, x, y, z);
  }

  /** @returns {boolean} False if it is in the air. */
  jump(speed) {
    check('character.jump', speed, 0, 0);
    return this.#entity.host.jump(this.#entity.id, speed) !== 0;
  }

  get grounded() {
    return this.#entity.host.isGrounded(this.#entity.id) !== 0;
  }
}

class RulesBody {
  #entity;

  constructor(entity) {
    this.#entity = entity;
    this.character = new RulesCharacter(entity);
  }

  /** Metres per second. */
  get velocity() {
    const { host, id } = this.#entity;
    host.velocity(id);
    return new Vec3(host.numbers[0], host.numbers[1], host.numbers[2]);
  }

  set velocity({ x, y, z }) {
    check('physics.velocity', x, y, z);
    this.#entity.host.setVelocity(this.#entity.id, x, y, z);
  }

  /**
   * Pushes it once, in newton seconds.
   *
   * @param point - Where in the world. Beside its center of mass, this turns it too. Without a point, it is
   * pushed at the center.
   */
  applyImpulse({ x, y, z }, point) {
    const { host, id } = this.#entity;
    check('applyImpulse', x, y, z);
    if (!point) return host.impulse(id, x, y, z);
    check('The point of applyImpulse', point.x, point.y, point.z);
    host.impulseAt(id, x, y, z, point.x, point.y, point.z);
  }

  /** Puts it at rest where the entity is. */
  teleport() {
    this.#entity.network.teleport();
  }
}
explain(
  RulesBody.prototype,
  ['body', 'collider', 'joint', 'applyForce', 'setRemote'],
  (name) =>
    `Rules cannot use this.entity.physics.${name}. They have velocity, applyImpulse, teleport and character.`,
);

class RulesNetworkObject {
  #entity;
  isSpawned = true;
  /** Of a player. The server is none. */
  isOwner = false;
  hasAuthority = true;
  /** Only for players. */
  isFar = false;

  constructor(entity, owner, prefab) {
    this.#entity = entity;
    /** The id of the player it belongs to, or 0. */
    this.owner = owner;
    /** The path of the prefab that it was spawned from. Null for an object of the scene. */
    this.prefab = prefab;
  }

  get id() {
    return this.#entity.id;
  }

  /** @param player - One of `players`, its id, or null for nobody. */
  setOwner(player) {
    const owner = idOfPlayer(player);
    if (owner !== this.owner) this.owner = this.#entity.host.setOwner(this.#entity.id, owner);
  }

  /** What its owner gave `sendInput`, or null. */
  get input() {
    return JSON.parse(this.#entity.host.input(this.#entity.id));
  }

  /** Puts it somewhere at once, also what its owner moves. */
  teleport(position = this.#entity.getPosition(), rotation = this.#entity.getRotation()) {
    const { x, y, z } = position;
    const { x: rx, y: ry, z: rz, w } = rotation;
    check('teleport', x, y, z);
    check('teleport', rx, ry, rz, w);
    this.#entity.host.teleport(this.#entity.id, x, y, z, rx, ry, rz, w);
  }
}
explain(
  RulesNetworkObject.prototype,
  [
    ...['vars', 'set', 'call', 'on', 'once', 'scope', 'sendInput'],
    ...['isPredicted', 'isGrounded', 'isNew'],
  ],
  (name) =>
    `Rules cannot use this.entity.network.${name}. A field with @synced is there for all games, and a function with @all or @owner runs in them.`,
);

export const idOfPlayer = (player) => (isVector(player) ? player.id : (player ?? 0));

/** The scripts with rules of an entity, by their names, as `entity.script` has them in games. */
class RulesScripts {
  enabled = true;

  /** Null for one that only runs in games too. */
  get(name) {
    return Object.getOwnPropertyDescriptor(this, name)?.value ?? null;
  }

  has(name) {
    return this.get(name) !== null;
  }
}

/** An entity as rules see it, with the names of PlayCanvas and Easel for what a server has. */
export class RulesEntity extends RulesPlace {
  #events;
  #isDestroyed = false;
  #scripts = new RulesScripts();
  /** @type {object[]} */
  scripts = [];
  /** Why its scripts are not there yet, if a rule spawned it right now. */
  isStarting = false;
  /** Where it was, once it is gone. */
  last = null;

  constructor(rules, id, { name, owner, prefab, scene }) {
    super(rules.host, name);
    this.#events = new Emitter(rules);
    this.id = id;
    /** Its id in the scene file. */
    this.guid = scene;
    this.physics = new RulesBody(this);
    this.network = new RulesNetworkObject(this, owner, prefab);
  }

  get script() {
    if (!this.isStarting) return this.#scripts;
    throw new Error(this.whyNot('scripts', '<script>'));
  }

  whyNot(what, name) {
    return `The ${what} of “${this.name}” start after the function that spawned it. Give them values with network.spawn(prefab, { scripts: { ${name}: { <field>: value } } }).`;
  }

  /** @param components - What packages describe, whose properties cannot be used until {@link created}. */
  starts(components) {
    this.isStarting = true;
    this.soon = components.map(({ type, property }) => {
      explain(this, [property], () => this.whyNot('components', `'${type}'`));
      return property;
    });
  }

  /** Its scripts are made next. */
  created() {
    this.isStarting = false;
    for (const property of this.soon ?? []) delete this[property];
  }

  /** @param last - Where it was: position, rotation and scale. */
  end(last) {
    this.last = last;
    this.network.isSpawned = false;
  }

  /** @param property - The name that a component has here, besides that of its type. */
  addScript(name, script, property) {
    this.#scripts[name] = script;
    if (property) this[property] = script;
    this.scripts.push(script);
  }

  /** @param why - What to say if a rule wants to use the script. */
  explainScript(name, why) {
    explain(this.#scripts, [name], () => why);
  }

  get enabled() {
    return this.network.isSpawned && !this.#isDestroyed;
  }

  set enabled(_) {
    throw new Error(
      `Rules cannot switch “${this.name}” on or off. Destroy it, or sync a field and switch it off in <field>Changed.`,
    );
  }

  readPose() {
    if (!this.last) return super.readPose();
    this.host.numbers.set(this.last);
    return this.host.numbers;
  }

  setPosition(x, y, z) {
    if (isVector(x)) ({ x, y, z } = x);
    check('setPosition', x, y, z);
    this.host.setPosition(this.id, x, y, z);
  }

  setRotation(x, y, z, w) {
    if (isVector(x)) ({ x, y, z, w } = x);
    check('setRotation', x, y, z, w);
    this.host.setRotation(this.id, x, y, z, w);
  }

  setEulerAngles(x, y, z) {
    if (isVector(x)) ({ x, y, z } = x);
    this.setRotation(new Quat().setFromEulerAngles(x, y, z));
  }

  translate(x, y, z) {
    if (isVector(x)) ({ x, y, z } = x);
    this.setPosition(this.getPosition().add(new Vec3(x, y, z)));
  }

  /** Turns it around the axes of the world, in degrees. */
  rotate(x, y, z) {
    if (isVector(x)) ({ x, y, z } = x);
    this.setRotation(new Quat().setFromEulerAngles(x, y, z).mul(this.getRotation()));
  }

  getLocalScale() {
    const numbers = this.readPose();
    return new Vec3(numbers[7], numbers[8], numbers[9]);
  }

  /** Only of what players see. Its collider keeps its size. */
  setLocalScale(x, y, z) {
    if (isVector(x)) ({ x, y, z } = x);
    check('setLocalScale', x, y, z);
    this.host.setScale(this.id, x, y, z);
  }

  /** It goes when the function that runs now is done. */
  destroy() {
    this.#isDestroyed = true;
    this.host.despawn(this.id);
  }

  on(event, listener, scope = this) {
    this.#events.on(event, listener, scope);
    return this;
  }

  once(event, listener, scope = this) {
    this.#events.once(event, listener, scope);
    return this;
  }

  off(event, listener) {
    this.#events.off(event, listener);
    return this;
  }

  fire(event, ...args) {
    this.#events.fire(event, ...args);
    return this;
  }
}
for (const [name, what] of Object.entries(ONLY_IN_GAMES)) {
  explain(RulesEntity.prototype, [name], () => onlyInGames('this.entity', name, what));
}
explain(
  RulesEntity.prototype,
  NOT_THERE,
  (name) =>
    `Rules cannot use this.entity.${name}. Attributes of the type Entity name other objects, and this.app.network.findByName finds networked ones.`,
);
