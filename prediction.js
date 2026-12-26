import { Quat, Vec3 } from 'playcanvas';
import { MovementCode } from './movement-code.js';

/** After a game stood still, the server went on without it. */
const MAX_DELAY = 0.25;
/** Smaller corrections in metres are not told. */
const NOTABLE = 0.001;
/**
 * Also these, in the first answer. A game begins at a rounded place, and what stands there trembles a bit
 * differently until it hears the exact one. A lost step is far more than that.
 */
const NOTABLE_AT_FIRST = 0.02;

/** Inputs go out this often in a second. Each packet has all that were not answered yet. */
const PACKET_RATE = 30;

/**
 * Lets a game move the characters of its own player at once, with the same code as the server: see
 * `docs/multiplayer.md`. It also shows lifts and doors that move by themselves where they are now.
 * Without a server it moves them alone.
 *
 * Nothing is loaded until an object needs it.
 */
export class Prediction {
  constructor(network) {
    this.network = network;
    /** The WebAssembly, once it is needed. */
    this.loading = null;
    /** @type {MovementCode | null} Null until the scene is in it. */
    this.code = null;
    this.isBroken = false;
    /** Another one for each scene and connection, so that what still loads for the last one is ignored. */
    this.turn = 0;
    this.scene = null;
    /** The objects that the code knows, by their numbers. @type {Map<number, Item>} */
    this.items = new Map();
    this.files = new Map();
    this.elapsed = this.steps = this.clock = 0;
    this.before = null;
    this.hasPaths = false;
    /** Without a server: the objects that can be networked, with what is known of them. */
    this.local = new Map();
    this.localScene = this.localTurn = null;
    this.lastId = 0;
    /** Without a server: what rules changed before the object is predicted. */
    this.states = new WeakMap();
  }

  /** Seconds of a step, as on the server. */
  get step() {
    return 1 / this.network.tickRate;
  }

  // --- With a server ---------------------------------------------------------------------------

  /** The server spawned something, or gave it to someone else. */
  onChange(record) {
    if (this.code) void this.add(record.data.id, record);
    else if (this.isOwn(record)) void this.start(this.network.scene);
  }

  isOwn({ data, latest }) {
    return !!data.predicted && latest.owner === this.network.playerId;
  }

  remove(id) {
    const item = this.items.get(id);
    if (!item) return;
    this.items.delete(id);
    this.release(item);
    this.try(() => this.code?.ask({ t: 'despawn', id }));
  }

  setVars(id, vars) {
    if (this.items.get(id)?.isIn) this.try(() => this.code.ask({ t: 'vars', id, vars }));
  }

  /** Every packet that says where something is, as it came. */
  receive(packet, id) {
    if (!this.code) return;
    const moved = this.try(() => this.code.receive(packet));
    const item = this.items.get(id);
    if (!item) return;
    const least = item.isAnswered ? NOTABLE : NOTABLE_AT_FIRST + this.network.precision;
    item.isAnswered = true;
    if (moved > least) item.source.object?.fire('corrected', moved);
  }

  /** Before the objects of others are put where they were. */
  update() {
    const { network } = this;
    const now = network.now();
    const passed = Math.min(now - (this.before ?? now), MAX_DELAY);
    this.before = now;
    if (!this.code) return;
    for (const [id, item] of this.items) {
      const { isIn, isPredicted, isRefused, source } = item;
      if (!isIn || !source.object) continue;
      const isWanted = this.isOwn(source) && !isRefused;
      if (isPredicted && !isWanted) {
        this.release(item);
        this.try(() => this.code.ask({ t: 'stop', id }));
      } else if (!isPredicted && isWanted && network.isTimed) {
        // An input that is sent now arrives when the server is there.
        this.predict(id, item, network.time + network.latency / 2);
      }
    }
    const steps = this.advance(passed);
    if (!this.code || steps === 0) return;
    this.steps += steps;
    if (this.steps < this.network.tickRate / PACKET_RATE) return;
    this.steps = 0;
    for (const id of this.predicted()) {
      const packet = this.try(() => this.code.inputs(id));
      if (packet) network.sendPacket(packet);
    }
  }

  /**
   * After those of others were put there.
   * @param time When that was.
   */
  show(dt, time) {
    if (!this.code) return;
    const own = this.showOwn(dt, time);
    if (own === null) return; // others are shown late, and so are lifts then
    for (const [id, { isIn, isPredicted, isPath, source }] of this.items) {
      const { object } = source;
      if (!isIn || isPredicted || !object?.isRemote) continue;
      if (isPath)
        this.put(
          object,
          this.try(() => this.code.path(id, own)),
        );
      else if (this.hasPaths) {
        const { position, rotation } = object.pose();
        this.put(
          object,
          this.try(() => this.code.carry(id, position, rotation, time, own, dt)),
        );
      }
    }
  }

  // --- Without a server --------------------------------------------------------------------------

  /** The time that lifts and doors go by. Null if nothing needs one. */
  get localTime() {
    return this.code && this.network.state === 'offline' ? this.clock + this.elapsed : null;
  }

  /** @param path Of the last scene that was loaded, which has all that does not move. */
  setLocalScene(path) {
    if (path === null || path === this.localScene) return;
    this.localScene = path;
    if (this.network.state === 'offline') this.stop();
  }

  /** The game goes to another scene, which can be the same one again. */
  leaveLocalScene() {
    this.localScene = null;
    this.stop();
  }

  /** @param source Its `scene` id or the path of its `prefab`. */
  addLocal(object, source) {
    const path = source.scene && this.localScene;
    // Lifts and doors move around where they began, also after a game with a server left them elsewhere.
    this.local.set(object, { ...source, object, path, start: object.pose() });
  }

  removeLocal(object) {
    const id = this.local.get(object)?.id;
    this.local.delete(object);
    if (id !== undefined && this.network.state === 'offline') this.remove(id);
  }

  updateLocal(dt) {
    if (this.isBroken) return;
    if (this.turn !== this.localTurn) {
      if (!this.localScene || ![...this.local.keys()].some(hasMovement)) return;
      void this.start(this.localScene);
      this.localTurn = this.turn;
    }
    if (!this.code) return;
    for (const source of this.local.values()) {
      if (source.id === undefined && (source.prefab || source.path === this.localScene)) {
        source.id = ++this.lastId;
        void this.add(source.id, source);
      }
    }
    for (const [id, item] of this.items) {
      const { object } = item.source;
      if (
        item.isIn &&
        !item.isPredicted &&
        !item.isRefused &&
        !item.isPath &&
        hasMovement(object)
      ) {
        this.predict(id, item, this.clock);
        if (item.isRefused) {
          console.warn(
            `The predicted movement "${object.movement}" of "${object.entity.name}" is not there, or needs a Character Controller.`,
          );
        }
      }
    }
    this.advance(dt, () => {
      this.clock += this.step;
      for (const [id, { isIn, isPredicted, isPath, source }] of this.items) {
        if (!isIn || isPredicted || isPath) continue;
        const { position, rotation } = source.object.pose();
        this.code.see(id, this.clock, position, rotation);
      }
    });
    if (!this.code) return;
    for (const { id, velocity, force } of this.try(() => this.code.pushes()) ?? []) {
      push(this.items.get(id)?.source.object.entity.physics, velocity, force * this.step);
    }
    const time = this.clock - this.step + this.elapsed;
    this.showOwn(dt, time);
    for (const [id, { isIn, isPath, source }] of this.items) {
      if (isIn && isPath)
        this.put(
          source.object,
          this.try(() => this.code.path(id, time)),
        );
    }
  }

  /** A script changed variables, which can open a door. */
  setLocalVars(object, vars) {
    const id = this.local.get(object)?.id;
    if (id !== undefined) this.setVars(id, vars);
  }

  // --- Both ------------------------------------------------------------------------------------

  /** Forgets all, for another scene or connection. */
  stop() {
    this.turn += 1;
    for (const item of this.items.values()) this.release(item);
    this.items.clear();
    for (const source of this.local.values()) delete source.id;
    this.code = this.scene = this.before = null;
    this.elapsed = this.steps = this.clock = 0;
    this.hasPaths = false;
  }

  /** What a player holds down now. What was pressed for less than a step counts too. */
  hold(object, data) {
    object.held = data;
    if (typeof data !== 'object' || data === null) return;
    for (const [name, value] of Object.entries(data)) {
      if (value === true) (object.pressed ??= {})[name] = true;
    }
  }

  /** The numbers of the fields with `@predicted` of a script, or null while nothing predicts them here. */
  stateOf(object, name) {
    if (object?.movement !== name) return null;
    if (object.isPredicted) return this.try(() => this.code.state(this.predictedId(object)));
    return null;
  }

  /** Rules changed them, without a server. */
  setState(object, state) {
    if (object.isPredicted) this.try(() => this.code.setState(this.predictedId(object), state));
    else if (object) this.states.set(object, state); // until it is
  }

  /** Without a server, the rules have other numbers for objects. */
  predictedId(object) {
    return this.network.state === 'offline' ? this.local.get(object)?.id : object.id;
  }

  /** A script put it somewhere, without a server. */
  teleport(object) {
    const item = this.items.get(this.local.get(object)?.id);
    if (item?.isPredicted) item.isPredicted = false; // begins again there
  }

  async start(scene) {
    if (this.isBroken || this.scene === scene) return;
    this.stop();
    this.scene = scene;
    const { turn } = this;
    try {
      this.loading ??= loadCode(this.network.movements);
      const code = await this.loading;
      if (turn !== this.turn) return;
      const { tickRate } = this.network;
      if (!(await this.ask(code, () => code.start(scene, tickRate)))) return;
      this.code = code;
      // Rules began before it was loaded, and doors open by their time.
      this.clock = this.network.rules.time;
    } catch (error) {
      if (turn === this.turn) this.fail(error);
      return;
    }
    if (this.network.state === 'offline') return; // updateLocal adds them
    for (const record of this.network.records.values()) void this.add(record.data.id, record);
  }

  /**
   * Asks again until the code has the files it needs. False if nobody wants it anymore.
   * @param {() => { missing: string[] }} request
   */
  async ask(code, request) {
    const { turn } = this;
    const given = new Set();
    for (;;) {
      const { missing } = request();
      if (missing.length === 0) return true;
      if (missing.every((path) => given.has(path))) throw new Error(`Cannot read ${missing}`);
      await Promise.all(missing.map((path) => this.load(code, path)));
      if (turn !== this.turn) return false;
      for (const path of missing) given.add(path);
    }
  }

  /** Once, also if several objects wait for it. */
  load(code, path) {
    if (!this.files.has(path)) {
      const loading = this.addFile(code, path);
      loading.catch(() => this.files.delete(path)); // so the next one tries again
      this.files.set(path, loading);
    }
    return this.files.get(path);
  }

  async addFile(code, path) {
    const response = await fetch(import.meta.env.BASE_URL + path);
    // Vite answers with a page for files that do not exist.
    const isThere = response.ok && !response.headers.get('content-type')?.includes('text/html');
    code.addFile(path, isThere ? new Uint8Array(await response.arrayBuffer()) : new Uint8Array());
  }

  /** @param source A record of the network, or what {@link addLocal} knows. */
  async add(id, source) {
    if (this.items.has(id)) return;
    const { turn, code } = this;
    /** @typedef {{ source: object, isIn: boolean, isPredicted: boolean, isAnswered: boolean, isPath: boolean, isRefused: boolean }} Item */
    const item = {
      ...{ source, isIn: false, isPredicted: false, isAnswered: false },
      ...{ isPath: false, isRefused: false },
    };
    this.items.set(id, item);
    try {
      item.data = source.data ?? this.describe(id, source);
      const spawn = () => code.ask({ t: 'spawn', object: item.data });
      if (!(await this.ask(code, spawn))) return;
      if (this.items.get(id) !== item) {
        if (!this.items.has(id)) code.ask({ t: 'despawn', id });
        return;
      }
      // What was said about it while the files loaded.
      const { vars, time, position, rotation } = source.latest ?? {};
      if (vars) code.ask({ t: 'vars', id, vars });
      if (position || rotation) {
        const { data } = item;
        code.see(id, time, position ?? data.position, rotation ?? data.rotation);
      }
      item.isIn = true;
      item.isPath = item.data.authority === 'server' && code.path(id, 0) !== null;
      this.hasPaths ||= item.isPath;
    } catch (error) {
      // The rest can still be predicted. Whoever touches this one is corrected.
      if (turn === this.turn) console.error('An object is left out of prediction:', error);
    }
  }

  describe(id, { object, scene, prefab, start }) {
    const { authority, vars } = object;
    return { id, owner: 0, authority, scene, prefab, vars, ...start };
  }

  predict(id, item, time) {
    const { source, data } = item;
    this.try(() => {
      if (!source.data) {
        const { position, rotation } = source.object.pose();
        this.code.see(id, time, position, rotation);
      }
      const { differs, predicts } = this.code.ask({ t: 'predict', object: data, time });
      item.isRefused = !predicts;
      if (differs) {
        console.warn(
          'Characters are not predicted, because this game and its server were built from different code or scenes. Save the scene, and start the server and the game again.',
        );
      }
      if (!predicts) return;
      item.isPredicted = true;
      item.isAnswered = false;
      source.object.setPredicted(true);
      const state = this.states.get(source.object);
      if (state) this.code.setState(id, state);
      this.states.delete(source.object);
    });
  }

  release(item) {
    if (!item.isPredicted) return;
    item.isPredicted = false;
    item.source.object?.setPredicted(false);
  }

  *predicted() {
    for (const [id, { isPredicted }] of this.items) if (isPredicted) yield id;
  }

  /** Takes the steps of the time that passed. Gives how many. */
  advance(passed, beforeStep) {
    const { step } = this;
    this.elapsed += passed;
    let steps = 0;
    this.try(() => {
      for (; this.elapsed >= step; this.elapsed -= step) {
        beforeStep?.();
        for (const id of this.predicted()) {
          const { object } = this.items.get(id).source;
          const { held = null, pressed } = object;
          const input = pressed ? { ...held, ...pressed } : held;
          object.pressed = null;
          this.code.advance(id, input);
        }
        steps += 1;
      }
    });
    return steps;
  }

  /** Shows the own characters. Gives the time at which they are shown, or null without any. */
  showOwn(dt, time) {
    const alpha = this.elapsed / this.step;
    let shownTime = null;
    for (const id of this.predicted()) {
      const { object } = this.items.get(id).source;
      const shown = this.try(() => {
        shownTime ??= this.code.shownTime(id, alpha);
        return this.code.show(id, alpha, dt, time);
      });
      this.put(object, shown);
      if (shown) object.isGrounded = shown.isGrounded;
    }
    return this.code && shownTime;
  }

  put(object, place) {
    if (!place) return;
    object.entity.setPosition(position.set(...place.position));
    object.entity.setRotation(rotation.set(...place.rotation));
    object.shown = null; // it is not where the server said anymore
  }

  /** Nothing works after a mistake in the code, so the game goes on without. */
  try(action) {
    try {
      return action();
    } catch (error) {
      this.fail(error);
      return null;
    }
  }

  fail(error) {
    if (this.isBroken) return;
    this.stop();
    this.isBroken = true;
    console.error(
      'The game goes on without prediction, so own characters react late, or not at all without a server.',
      error,
    );
  }
}

const position = new Vec3();
const rotation = new Quat();

const hasMovement = ({ movement, authority }) => movement !== '' && authority === 'server';

/**
 * As the server does it: up to the velocity that it would go on with, with no more than a force.
 * @param most - The impulse of that force in a step, in newton seconds.
 */
function push(physics, velocity, most) {
  const body = physics?.body;
  if (!body?.isDynamic()) return;
  const speed = Math.hypot(...velocity);
  if (speed === 0) return;
  const [x, y, z] = velocity.map((value) => value / speed);
  const own = body.linvel();
  const lacking = speed - (own.x * x + own.y * y + own.z * z);
  const impulse = Math.min(body.mass() * lacking, most);
  if (impulse > 0) physics.applyImpulse({ x: x * impulse, y: y * impulse, z: z * impulse });
}

async function loadCode(movements) {
  // In one piece, so that Build Game sees that the file is used.
  const response = await fetch(import.meta.env.BASE_URL + 'easel-net/movement.wasm');
  const bytes = new Uint8Array(response.ok ? await response.arrayBuffer() : []);
  if (bytes[0] !== 0 || bytes[1] !== 0x61) {
    throw new Error(
      'public/easel-net/movement.wasm is missing. Play in Easel, npm run dev and builds make it from server/.',
    );
  }
  return MovementCode.compile(bytes, movements);
}
