/** Milliseconds until a scene file that could not be read is tried again. */
const RETRIES = [500, 2000];

/** What a trip throws once it does not count anymore. */
class Superseded extends Error {}

/** The way to one scene. */
class Trip {
  /** @type {Promise<import('playcanvas').Entity>} The root of the scene, once its scripts started. */
  root = null;
  /** Whether the scene before is gone already. */
  isCommitted = false;
  /** Whether the scripts of the scene started, and hear what the server says. */
  isStarted = false;
  /** Whether no server is asked about the scene. */
  isAlone;
  /** Whether there was a server, which is gone. */
  isLeft = false;
  isOver = false;

  constructor(path, isAlone) {
    Object.assign(this, { path, isAlone });
    this.interrupted = new Promise((resolve, reject) => {
      this.goOnAlone = resolve;
      this.cancel = () => {
        this.isOver = true;
        reject(new Superseded('The game went to another scene.'));
      };
    });
    this.interrupted.catch(() => undefined);
    this.ended = new Promise((resolve) => (this.end = resolve));
  }

  check() {
    if (this.isOver) throw new Superseded('The game went to another scene.');
  }

  /** Until something is done, or nobody needs it anymore. */
  async wait(promise) {
    this.check();
    const result = await Promise.race([promise, this.interrupted]);
    this.check();
    return result;
  }
}

/**
 * Takes a game to the scene of its server, or to the one that the rules of a game that is played alone want.
 * The scenes that were there go away. One trip after the other: a new one ends the one before.
 */
export class Scenes {
  /** @type {Trip | null} The one that counts and is not done yet. */
  trip = null;
  /** @type {Trip | null} The next one waits until this is out of the way. */
  last = null;
  /** The roots of the scenes that are there, whoever loaded them. */
  roots = new Set();

  constructor(network, game) {
    Object.assign(this, { network, game });
    game.onLoadScene((path) => this.provide(path));
  }

  add(root) {
    this.roots.add(root);
    root.once('destroy', () => this.roots.delete(root));
  }

  /** Whether the scripts of the scene did not start yet, so they cannot hear anything. */
  get isStarting() {
    return this.trip !== null && !this.trip.isStarted;
  }

  /**
   * Resolves once everything is there. Throws if the scene cannot be loaded, or if the game went elsewhere
   * meanwhile: see {@link isElsewhere}.
   *
   * @param {object} options
   * @param {object} [options.file] - What is in it, if that was read already.
   * @param {boolean} [options.canStay] - Whether a scene with this path that is there already will do.
   * @param {() => Promise<void>} [options.enter] - Asks the server what is in it. The scripts of a scene that
   *   is loaded wait for the answer.
   * @param {() => Promise<void>} [options.settle] - Waits for what else has to be there.
   */
  async go(path, { file, canStay = false, enter, settle }) {
    const { trip: current, last } = this;
    // One that waits for no server can end at the same place.
    if (!(canStay && current?.isAlone && current.path === path)) current?.cancel();
    const trip = new Trip(path, !enter);
    this.trip = this.last = trip;
    trip.root = this.load(trip, last, { file, canStay, enter });
    try {
      await trip.root;
      if (settle && !trip.isAlone) await trip.wait(settle());
    } finally {
      trip.hideLoading?.();
      if (this.trip === trip) this.trip = null;
      trip.end();
    }
  }

  async load(trip, last, { file, canStay, enter }) {
    await last?.ended;
    trip.check();
    const { game } = this;
    const { path } = trip;
    const there = canStay ? await trip.wait(game.findScene(path)?.catch(() => null)) : null;
    if (there) {
      trip.isStarted = true;
      await trip.wait(enter?.());
      return there;
    }

    trip.hideLoading = game.showLoading(path);
    const scene = file ?? (await this.read(trip));
    // Two scenes with the same objects cannot be there at once, so the old one goes first.
    for (const root of [...this.roots]) root.destroy();
    trip.isCommitted = true;
    const root = await game.addScene(scene, {
      prepare: async () => {
        if (!trip.isAlone) await trip.wait(enter());
        trip.check();
      },
    });
    trip.isStarted = true;
    return root;
  }

  async read(trip) {
    for (const delay of [...RETRIES, null]) {
      try {
        return await trip.wait(this.game.loadScene(trip.path));
      } catch (error) {
        if (delay === null || trip.isOver) throw error;
        await trip.wait(new Promise((resolve) => setTimeout(resolve, delay)));
      }
    }
    return undefined;
  }

  /**
   * There is no server anymore. The game stays in the scene that it is in, or if that is gone, goes on to the
   * next one and plays alone there.
   */
  leave() {
    const { trip } = this;
    if (!trip || trip.isAlone) return;
    trip.isAlone = trip.isLeft = true;
    if (trip.isCommitted) trip.goOnAlone();
    else this.cancel();
  }

  cancel() {
    this.trip?.cancel();
    this.trip = null;
  }

  /** The game itself loads a scene. It gets the one of its server instead of another copy. */
  provide(path) {
    const { trip, network } = this;
    if (trip?.path === path) return trip.root;
    // Such as its menu, after the connection was lost on the way.
    if (trip?.isLeft) this.cancel();
    if (network.state === 'offline' || path !== network.scene) return null;
    return this.game.findScene(path);
  }
}

/** Whether a trip only ended because of a newer one, or because nobody needs it anymore. */
export const isElsewhere = (error) => error instanceof Superseded;
