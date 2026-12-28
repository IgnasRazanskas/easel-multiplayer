import { Quat, Script, Vec3 } from 'playcanvas';
import { showInPage } from './errors.js';
import { kindOf, nameOf, newStrayMark } from './marks.js';
import { isMovement } from './movement.js';
import { Rules } from './runtime.js';
import { connectScript, LEFT_OUT, NetworkScript } from './script.js';
import { isElsewhere } from '../scenes.js';

/** The player of a game that is played alone. */
const PLAYER = 1;
/** The scene objects with this tag say where players start, as on a server. */
const SPAWN_POINT = 'spawn-point';
const SCRIPT = 'script:';

/** An object that rules can see, with what the scene or prefab file says about its scripts. */
class Item {
  id = 0;
  prefab = null;
  /** While its prefab still loads: where it will be, and what to do once it is there. */
  waiting = null;
  /** What the game called before its rules started. */
  calls = [];
  /** Whether scripts heard that it is there. */
  isTold = false;
  /** For what rules move without physics: where it was in the last step, and where it is. */
  from = null;
  to = null;

  /**
   * @param scripts - Those that are switched on, as `World::scripts` has them on a server.
   * @param scene - Its id, if it is an object of the scene.
   * @param entities - All of its scene or prefab, by the ids that attributes have.
   */
  constructor(object, scripts = [], scene = null, entities = new Map()) {
    Object.assign(this, { object, scripts, scene, entities });
  }

  get entity() {
    return this.object.entity;
  }
}

/**
 * Runs the rules of a game that is played alone, in the page, step by step with its physics. There is no
 * server then, and no connection. The rest of the game cannot tell the difference.
 *
 * They start with the second step of physics, so that the scene is there and rays hit it, unless a script
 * connected or hosted by then.
 */
export class LocalRules {
  /** @type {Rules | null} */
  rules = null;
  /** Whether this game is played alone and has rules. True before they start, too. */
  isActive = false;
  /** Whether this build of the game does not have them, see `prepare.mjs`. */
  isLeftOut = false;
  /** What scripts with rules are on, or could be seen by them. By their NetworkObjects. */
  known = new Map();
  /** @type {Map<number, Item>} By the numbers that they have for the rules. */
  objects = new Map();
  /** Scripts by the names that scenes have. */
  types = new Map();
  /** Whether the scene has rules already, and the player is not in it yet. */
  isLoading = false;
  /** What was added and has not started. */
  added = [];
  /** What happens once the rules that run now are done, in this order. */
  events = [];
  /** The prefab that is added now for the rules. */
  expected = null;
  spawnPoints = [];
  /** The path of the scene that the game is in. Null if its file has no name. */
  scene = null;
  /** The scene that rules want to go to: its path, and what is in it once that was read. */
  wanted = null;
  /** The one that is there since then, until its rules started. */
  arrived = null;
  moving = new Set();
  last = (this.time = this.alpha = this.nextSpawnPoint = 0);

  constructor(network, game) {
    Object.assign(this, { network, game, app: network.app });
    this.player = { id: PLAYER, name: 'Player', data: null };
    this.app.on('physics:step', this.step, this);
    this.app.on('physics:frame', this.show, this);
    this.app.once('destroy', () => {
      this.stop();
      this.app.off('physics:step', this.step, this);
      this.app.off('physics:frame', this.show, this);
    });
  }

  // --- For the network -------------------------------------------------------------------------

  /** A scene or prefab, before its scripts start. */
  add({ kind, path, root, objects, entities }) {
    const starting = [];
    if (kind === 'scene') this.scene = path ?? this.scene;
    if (this.isActive) this.network.scene = this.scene;
    for (const { id, components, tags } of objects) {
      const entity = entities.get(id);
      const object = entity?.network;
      const scripts = [];
      for (const component of components) {
        const { type, enabled } = component;
        const isScript = type.startsWith(SCRIPT);
        const name = isScript ? type.slice(SCRIPT.length) : type;
        const script = isScript ? entity.script?.[name] : codeOf(type, entity);
        const hasRules = script instanceof NetworkScript;
        if (!isScript && !hasRules) continue;
        // One that extends the class of another package can have the same tags for that one.
        const isPlain = !hasRules && script && Object.getPrototypeOf(script.constructor) === Script;
        const stray = isPlain && newStrayMark(script.constructor);
        if (stray) console.error(`The script “${name}”: ${stray}`);
        if (hasRules && !object) {
          const where =
            kind === 'prefab'
              ? 'It has to be on the top object of its prefab, and that'
              : 'The object';
          console.error(
            `The ${kindOf(name)} “${name}” on “${entity.name}” has rules, which do not run. ${where} needs a Network Object component.`,
          );
        } else if (hasRules) {
          // Easel wrote that into the class with the functions that it emptied.
          if (script.constructor.leftOut) this.isLeftOut = true;
          else this.types.set(nameOf(script.constructor), script.constructor);
          const start = connectScript(script, object);
          if (!isScript) starting.push(start);
        }
        if (enabled === false) continue;
        if (hasRules && object && isMovement(script.constructor)) object.movement ||= name;
        const fields = isScript && this.app.scripts.getSchema?.(name)?.attributes;
        scripts.push({ name, attributes: isScript ? component.attributes : component, fields });
      }
      if (tags?.includes(SPAWN_POINT)) this.addSpawnPoint(entity);
      if (!object) continue;
      const item = this.keep(new Item(object, scripts, kind === 'scene' ? id : null, entities));
      if (kind === 'scene' && this.isActive) {
        this.added.push(item);
        this.give(item);
      }
    }
    this.start();
    if (this.expected?.root === root) this.spawned(this.expected);
    for (const start of starting) start();
  }

  keep(item) {
    this.known.set(item.object, item);
    item.entity.once('destroy', () => this.remove(item));
    return item;
  }

  addSpawnPoint(entity) {
    this.spawnPoints.push(entity);
    entity.once('destroy', () => {
      this.spawnPoints = this.spawnPoints.filter((other) => other !== entity);
    });
  }

  /** What a player moves is theirs if there is only one, such as a character that is placed in the scene. */
  give({ object, scene }) {
    if (scene !== null && object.authority === 'owner') object.owner = PLAYER;
  }

  /** Gets ready to play alone, if nobody connects. The rules run from the next steps on. */
  start() {
    if (this.isActive || this.network.state !== 'offline' || this.types.size === 0) return;
    this.isActive = true;
    this.network.playerId = PLAYER;
    this.network.players = new Map([[PLAYER, this.player]]);
    this.network.scene = this.scene;
    this.added = [...this.known.values()].filter(({ scene }) => scene !== null);
    for (const item of this.added) this.give(item);
    // Of what is predicted, if that began before.
    this.time = this.network.prediction.localTime ?? 0;
  }

  /** A server decides from now on, or the game ends. What rules spawned goes away. */
  stop() {
    if (!this.isActive) return;
    this.isActive = false;
    this.leave();
    this.network.playerId = 0;
    this.network.players = new Map();
    this.network.scene = null;
  }

  /** Forgets the rules that run now, and all that they had. */
  leave() {
    this.rules = this.wanted = this.arrived = null;
    const items = [...this.objects.values()];
    this.objects.clear();
    this.moving.clear();
    this.added = [];
    this.events = [];
    this.time = this.alpha = this.nextSpawnPoint = 0;
    for (const item of items) if (!item.waiting) this.tell('despawn', item);
    for (const { object } of this.known.values()) object.owner = 0;
    for (const item of items) {
      item.object.id = item.object.owner = item.id = 0;
      if (item.prefab !== null) item.entity?.destroy();
    }
  }

  // --- Another scene ---------------------------------------------------------------------------

  /**
   * Rules want to go to another scene. Unlike on a server, its file takes a moment to read, and until then
   * the game goes on.
   */
  want(path) {
    const wanted = { path, file: null };
    const before = this.wanted;
    this.wanted = wanted;
    this.game.loadScene(path).then(
      (file) => (wanted.file = file),
      (error) => {
        if (this.wanted === wanted) this.wanted = before;
        console.error(`The game stays in its scene, as ${path} cannot be loaded:`, error);
      },
    );
  }

  /** The same as on a server: the scripts end, and everything but the player is new. */
  async changeScene() {
    const { network, wanted, rules } = this;
    const { path, file } = wanted;
    this.run(() => rules.stop());
    if (this.rules !== rules) return; // what they set made a script connect, or start anew
    network.scene = path;
    network.fire('scenechange', path);
    if (this.rules !== rules) return;
    this.leave();
    network.prediction.leaveLocalScene();
    try {
      await network.scenes.go(path, { file });
      if (this.isActive) this.arrived = path;
    } catch (error) {
      if (!isElsewhere(error)) console.error(`Could not load ${path}:`, error);
    }
  }

  /** The game calls a rule. It runs when the script that calls is done, and nothing of it is trusted. */
  call(object, name, args) {
    const item = this.known.get(object);
    // Those without a script are for the Rust code of a server.
    if (!this.isActive || !item || !name.includes('.')) return false;
    if (item.id === 0 && !this.added.includes(item)) return false;
    const text = JSON.stringify(args ?? null);
    const run = (rules) => rules.called(item.id, name, text, PLAYER);
    if (item.id === 0) {
      item.calls.push(run);
      return true;
    }
    const { rules } = this;
    queueMicrotask(() => {
      if (this.rules !== rules) return;
      this.run(() => run(rules));
      this.rules?.flush();
    });
    return true;
  }

  /** Starts anew, for a player with another name. What rules spawned goes away. */
  restart({ name = 'Player', data = null } = {}) {
    if (this.isLeftOut) {
      throw new Error(`This game cannot be played alone, because ${LEFT_OUT}.`);
    }
    this.stop();
    this.player = { id: PLAYER, name, data };
    this.start();
  }

  /** The number of the networked object that an entity is or is in, or 0. */
  idOf(entity) {
    for (let one = entity; one; one = one.parent) {
      const item = this.known.get(one.network);
      if (item) return item.id;
    }
    return 0;
  }

  find(id) {
    const item = this.objects.get(id);
    return item && !item.waiting ? item.entity : null;
  }

  /** The clock of the rules, which goes on between two steps. */
  get clock() {
    return this.time + this.alpha / this.network.tickRate;
  }

  /** Does something with the rules, and then what follows from it. */
  run(action) {
    action();
    while (this.rules && this.events.length > 0) this.events.shift()();
  }

  // --- Steps -----------------------------------------------------------------------------------

  step(dt) {
    this.start();
    if (!this.isActive) return;
    for (const item of this.moving) this.settle(item);
    const ready = this.added.filter(({ isInPhysics }) => isInPhysics);
    this.added = this.added.filter((item) => !item.isInPhysics);
    // The step that follows puts them into the physics, so that rays of rules hit them after it.
    for (const item of this.added) item.isInPhysics = true;
    if (this.rules) {
      this.time += dt;
      this.run(() => this.rules.tick(dt));
      if (this.rules && ready.length > 0) this.run(() => this.startAll(ready));
    } else if (ready.length > 0 || (this.arrived !== null && this.added.length === 0)) {
      this.isLoading = true;
      this.rules = new Rules(this.host(), this.types, this.network.movements);
      this.run(() => this.startAll(ready));
      this.isLoading = false;
      if (this.rules) this.run(() => this.rules.joined(JSON.stringify(this.player)));
      const { arrived } = this;
      this.arrived = null;
      if (arrived !== null) this.network.fire('sceneready', arrived);
    }
    if (this.rules && this.wanted?.file) void this.changeScene();
  }

  /** What was added together starts together, so its scripts can use each other. */
  startAll(items) {
    const { rules } = this;
    for (const item of items) this.enter(item, ++this.last);
    rules.start();
    for (const item of items) {
      if (this.objects.has(item.id)) rules.spawned(item.id);
      for (const call of item.calls.splice(0)) call(rules);
    }
    this.events.push(...items.map((item) => () => this.tell('spawn', item)));
  }

  /** Scripts hear that an object comes and goes, as with a server. */
  tell(event, item) {
    const { object, entity } = item;
    if (event === 'despawn' ? !item.isTold : !this.known.has(object)) return;
    item.isTold = event === 'spawn';
    tryIt(() => {
      object.fire(event);
      this.network.fire(event, entity);
    });
  }

  enter(item, id) {
    item.id = item.object.id = id;
    this.objects.set(id, item);
    if (item.isWatched) return;
    item.isWatched = true;
    this.watch(item, item.entity);
    // The colliders of what is in it are those of the object, as on a server.
    for (const entity of item.entities.values()) {
      if (entity !== item.entity && this.idOf(entity) === id) this.watch(item, entity);
    }
  }

  watch(item, entity) {
    for (const kind of ['trigger', 'collision']) {
      for (const phase of ['start', 'end']) {
        entity.on(kind + phase, (other) => {
          if (item.id === 0 || !this.rules) return;
          const [id, isStart] = [this.idOf(other), phase === 'start'];
          this.run(() => this.rules.touched(item.id, id, isStart, kind === 'trigger'));
        });
      }
    }
  }

  remove(item) {
    const { id, object } = item;
    this.known.delete(object);
    this.moving.delete(item);
    this.added = this.added.filter((other) => other !== item);
    if (!this.objects.has(id)) return;
    const last = this.place(item);
    this.objects.delete(id);
    if (this.rules) this.run(() => this.rules.despawned(id, ...last));
  }

  // --- What moves without physics --------------------------------------------------------------

  /** After the steps of a frame. Shows what moved between two of them, as physics does with its bodies. */
  show(alpha) {
    this.rules?.flush();
    this.alpha = this.rules ? alpha : 0;
    for (const item of this.moving) {
      const { from, to, entity } = item;
      if (from.isSame(to)) {
        this.moving.delete(item);
        to.apply(entity);
        continue;
      }
      entity.setPosition(position.lerp(from.position, to.position, alpha));
      entity.setRotation(rotation.slerp(from.rotation, to.rotation, alpha));
    }
  }

  /** Before the next step, it is where the last one put it. */
  settle(item) {
    item.to.apply(item.entity);
    item.from = item.to;
  }

  /** Physics shows what it simulates smoothly. What only rules move is shown smoothly here. */
  move(item, change) {
    const { entity, object } = item;
    if (entity.physics?.simulated) return change(entity);
    if (object.isPredicted) {
      change(entity);
      return object.teleport();
    }
    if (this.moving.has(item)) item.to.apply(entity);
    else item.from = new Pose(entity);
    change(entity);
    item.to = new Pose(entity);
    this.moving.add(item);
    return undefined;
  }

  // --- For the rules ---------------------------------------------------------------------------

  /** Position, rotation and scale. */
  place(item) {
    const { entity } = item;
    const { physics } = entity;
    // The entity itself is shown between two steps.
    const isBody = physics?.simulated === true;
    const moving = this.moving.has(item) ? item.to : null;
    const at = moving?.position ?? (isBody ? physics.position : entity.getPosition());
    const isTurned = isBody && !physics.character;
    const turn = moving?.rotation ?? (isTurned ? physics.rotation : entity.getRotation());
    const scale = entity.getLocalScale();
    return [at.x, at.y, at.z, turn.x, turn.y, turn.z, turn.w, scale.x, scale.y, scale.z];
  }

  /** The functions that `runtime.js` needs, as `host.rs` has them. */
  host() {
    const numbers = new Float64Array(16);
    const { objects, app } = this;
    const vector = (x, y, z) => new Vec3(x, y, z);
    /** Now, or once the prefab of a new object is there. */
    const act = (id, action) => {
      const item = objects.get(id);
      if (item?.waiting) item.waiting.actions.push(action);
      else if (item) action(item);
    };
    const physicsOf = (id) => objects.get(id)?.entity?.physics;
    return {
      numbers,
      time: () => this.time,
      scene: () => this.scene ?? '',
      loadScene: (path) => this.want(path),
      loading: () => JSON.stringify(this.isLoading ? [this.player] : []),
      objects: () => JSON.stringify([...objects.keys()]),
      describe: (id) => {
        const item = objects.get(id);
        if (!item) return undefined;
        const { object, prefab, scene, scripts, waiting } = item;
        const name = waiting ? waiting.name : item.entity.name;
        return JSON.stringify({ name, owner: object.owner, prefab, scene, scripts });
      },
      pose: (id) => {
        const item = objects.get(id);
        numbers.set(item ? (item.waiting?.pose ?? this.place(item)) : NOWHERE);
      },
      setPosition: (id, x, y, z) => {
        objects.get(id)?.waiting?.pose.splice(0, 3, x, y, z);
        act(id, (item) => {
          this.move(item, (entity) => entity.setPosition(x, y, z));
          const { physics } = item.entity;
          if (physics?.simulated) physics.teleport();
        });
      },
      setRotation: (id, x, y, z, w) => {
        objects.get(id)?.waiting?.pose.splice(3, 4, x, y, z, w);
        act(id, (item) => {
          this.move(item, (entity) => entity.setRotation(new Quat(x, y, z, w).normalize()));
          const { physics } = item.entity;
          // The next step turns a character.
          if (physics?.simulated && !physics.character) physics.teleport();
        });
      },
      setScale: (id, x, y, z) => {
        objects.get(id)?.waiting?.pose.splice(7, 3, x, y, z);
        act(id, ({ entity }) => entity.setLocalScale(x, y, z));
      },
      teleport: (id, x, y, z, rx, ry, rz, w) => {
        objects.get(id)?.waiting?.pose.splice(0, 7, x, y, z, rx, ry, rz, w);
        act(id, (item) => {
          this.moving.delete(item);
          item.entity.setPosition(x, y, z);
          item.entity.setRotation(new Quat(rx, ry, rz, w).normalize());
          item.object.teleport();
        });
      },
      velocity: (id) => {
        const { x, y, z } = physicsOf(id)?.body.linvel() ?? Vec3.ZERO;
        numbers.set([x, y, z]);
      },
      setVelocity: (id, x, y, z) =>
        act(id, ({ entity }) => entity.physics?.body.setLinvel({ x, y, z }, true)),
      impulse: (id, x, y, z) =>
        act(id, ({ entity }) => entity.physics?.applyImpulse(vector(x, y, z))),
      // Not `applyImpulse` with a point, which the files of older projects do not have.
      impulseAt: (id, x, y, z, px, py, pz) =>
        act(id, ({ entity }) =>
          entity.physics?.body.applyImpulseAtPoint(vector(x, y, z), vector(px, py, pz), true),
        ),
      moveCharacter: (id, x, y, z) => physicsOf(id)?.character?.move(vector(x, y, z)),
      jump: (id, speed) => {
        const character = physicsOf(id)?.character;
        if (!character?.grounded) return 0;
        character.jump(speed);
        return 1;
      },
      isGrounded: (id) => {
        const { object, entity } = objects.get(id) ?? {};
        return object?.isGrounded || entity?.physics?.character?.grounded ? 1 : 0;
      },
      raycast: (x, y, z, dx, dy, dz, distance, exclude) => {
        const from = vector(x, y, z);
        const hit = app.physics.raycast(from, vector(dx, dy, dz), distance, this.find(exclude));
        if (!hit) return 0;
        const { point, normal, entity } = hit;
        const id = this.idOf(entity);
        numbers.set([id, hit.distance, point.x, point.y, point.z, normal.x, normal.y, normal.z]);
        return 1;
      },
      spawn: (prefab, x, y, z, rx, ry, rz, rw, owner) =>
        this.spawn(prefab, [x, y, z], [rx, ry, rz, rw], owner === PLAYER ? PLAYER : 0),
      // Not while its own scripts run.
      despawn: (id) => act(id, (item) => this.events.push(() => this.destroy(item))),
      setOwner: (id, owner) => {
        const { object, waiting } = objects.get(id) ?? {};
        const old = object?.owner ?? 0;
        if (!object || old === owner || (owner !== 0 && owner !== PLAYER)) return old;
        if (waiting) object.owner = owner;
        else object.changeOwner(owner);
        this.events.push(() => this.rules.ownerChanged(id, owner, old));
        return owner;
      },
      setVar: (id, name, text) =>
        act(id, ({ object }) => tryIt(() => object.applyVars({ [name]: JSON.parse(text) }))),
      send: (id, to, player, name, text) => {
        const args = JSON.parse(text);
        if (to === 'player' && player !== PLAYER) return undefined;
        if (id === 0) return tryIt(() => this.network.hear(name, args, 0));
        return act(id, ({ object }) => {
          if (to !== 'owner' || object.owner === PLAYER) tryIt(() => object.receive(name, args, 0));
        });
      },
      input: (id) => JSON.stringify(objects.get(id)?.object.held ?? null),
      sceneObject: (id, guid) => {
        const entity = objects.get(id)?.entities?.get(guid);
        return this.known.get(entity?.network)?.id ?? 0;
      },
      place: (id, guid) => {
        const entity = objects.get(id)?.entities?.get(guid);
        return entity && JSON.stringify(describePlace(entity, this.known));
      },
      nextSpawnPoint: () => {
        const point = this.spawnPoints[this.nextSpawnPoint++ % (this.spawnPoints.length || 1)];
        const { x, y, z } = point?.getPosition() ?? Vec3.ZERO;
        const { x: rx, y: ry, z: rz, w } = point?.getRotation() ?? Quat.IDENTITY;
        const name = point?.name ?? 'Spawn Point';
        return JSON.stringify({ name, position: [x, y, z], rotation: [rx, ry, rz, w] });
      },
      setView: () => {}, // nothing is far away here
      kick: (_, reason) => console.warn(`Rules removed the player: ${reason}`),
      log: (text) => console.log(text),
      error: showInPage,
      now: () => performance.now(),
      movementState: (id, name) => {
        const state = this.network.prediction.stateOf(objects.get(id)?.object, name);
        return state ? JSON.stringify(state) : undefined;
      },
      setMovementState: (id, text) =>
        this.network.prediction.setState(objects.get(id)?.object, JSON.parse(text)),
    };
  }

  /** Its files may have to load first, so rules can already use what is not there yet. */
  spawn(prefab, at, turn, owner) {
    const id = ++this.last;
    const { rules } = this;
    const name = prefab.split('/').pop().replace('.prefab.json', '');
    const isTurned = turn.some((value) => value !== 0);
    const item = new Item({ id, owner, entity: null });
    Object.assign(item, { id, prefab });
    item.waiting = {
      name,
      pose: [...at, ...(isTurned ? turn : [0, 0, 0, 1]), 1, 1, 1],
      actions: [],
    };
    this.objects.set(id, item);
    const isCurrent = () => this.rules === rules && this.objects.get(id) === item;
    let isTaken = false;
    const load = async () => {
      const file = await this.game.loadPrefab(prefab);
      if (!isCurrent()) return;
      const root = await this.game.addPrefab(file, {
        position: new Vec3(...at),
        prepare: (root) => {
          if (isTurned) root.setRotation(...turn);
          root.physics?.teleport();
          isTaken = isCurrent();
          this.expected = isTaken ? { root, item } : null;
        },
      });
      if (!isTaken) root.destroy();
    };
    load().catch((error) => {
      console.error(`Could not spawn ${prefab}:`, error);
      if (!isCurrent()) return;
      this.objects.delete(id);
      this.run(() => rules.despawned(id, ...item.waiting.pose));
    });
    return id;
  }

  /**
   * The prefab of a new object is there, and its scripts start next. Its rules start here, so that what they
   * set is there when `initialize` runs.
   */
  spawned({ root, item }) {
    this.expected = null;
    const { rules } = this;
    const { id, prefab, waiting, object } = item;
    // Servers spawn prefabs without a Network Object too.
    const real = this.known.get(root.network) ?? this.keep(new Item(this.network.addObject(root)));
    real.prefab = real.object.prefab = prefab;
    real.object.owner = object.owner;
    real.object.isNew = true;
    this.enter(real, id);
    const entity = rules.entity(id);
    entity.name = root.name;
    entity.waiting = real.scripts;
    this.run(() => {
      for (const action of waiting.actions) action(real);
      rules.spawned(id);
    });
    this.tell('spawn', real);
  }

  destroy(item) {
    // Another rule can have been faster.
    if (!this.known.has(item.object)) return;
    this.tell('despawn', item);
    item.entity.destroy();
  }
}

/** What a package made of a component, which is somewhere on the entity. Undefined without rules. */
const codeOf = (type, entity) =>
  type.includes(':')
    ? Object.values(entity).find(
        (value) => value instanceof NetworkScript && nameOf(value.constructor) === type,
      )
    : undefined;

/** A mistake in what the game does with something is not one of the rules. */
function tryIt(action) {
  try {
    action();
  } catch (error) {
    console.error('What rules told the game led to an error:', error);
  }
}

const NOWHERE = [0, 0, 0, 0, 0, 0, 1, 1, 1, 1];
// Kept, so that showing many objects makes no garbage.
const position = new Vec3();
const rotation = new Quat();

class Pose {
  constructor(entity) {
    this.position = entity.getPosition().clone();
    this.rotation = entity.getRotation().clone();
  }

  apply(entity) {
    entity.setPosition(this.position);
    entity.setRotation(this.rotation);
  }

  isSame(other) {
    return this.position.equals(other.position) && this.rotation.equals(other.rotation);
  }
}

/** What `World::place` says on a server: relative to the networked object that it is in. */
function describePlace(entity, known) {
  let inside = entity.parent;
  while (inside && !known.get(inside.network)?.id) inside = inside.parent;
  const at = entity.getPosition().clone();
  const turn = entity.getRotation().clone();
  if (inside) {
    const back = inside.getRotation().clone().invert();
    back.transformVector(at.sub(inside.getPosition()), at);
    turn.copy(back.mul(turn));
  }
  return {
    name: entity.name,
    inside: inside ? known.get(inside.network).id : null,
    position: [at.x, at.y, at.z],
    rotation: [turn.x, turn.y, turn.z, turn.w],
  };
}
