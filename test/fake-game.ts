import { Entity, type Application, type Quat, type Vec3 } from 'playcanvas';
import { setup } from '../game/index.js';
import type { ComponentDescription, NetworkGame } from '../index.js';
import { fieldsOf } from '../rules/attributes.js';

/** An object as it is in a scene file, with only what these tests need. */
export interface SceneObject {
  id: string;
  parent?: string;
  tags?: string[];
  components: { type: string; enabled?: boolean; [field: string]: unknown }[];
}

/** A body that falls unless something else moves it, in place of Rapier. */
export class FakeBody {
  remote = false;
  speed = 0;
  /** The pushes at a point, with that point. */
  readonly pushes: number[][] = [];
  /** What scripts of the game use to move it. */
  readonly body = {
    linvel: () => ({ x: 0, y: this.speed, z: 0 }),
    setLinvel: ({ y }: { y: number }) => void (this.speed = y),
    applyImpulseAtPoint: (impulse: Vec3, point: Vec3) =>
      void this.pushes.push([...impulse.toArray(), ...point.toArray()]),
  };

  constructor(
    private readonly entity: Entity,
    private readonly gravity: number,
  ) {}

  get simulated(): boolean {
    return !this.remote;
  }
  get position(): Vec3 {
    return this.entity.getPosition();
  }
  get rotation(): Quat {
    return this.entity.getRotation();
  }
  applyImpulse({ y }: { y: number }): void {
    this.speed += y;
  }
  setRemote(isRemote: boolean): void {
    this.remote = isRemote;
    this.speed = 0;
  }
  teleport(): void {
    this.speed = 0;
  }
  step(dt: number): void {
    if (this.remote) return;
    this.speed -= this.gravity * dt;
    this.entity.translate(0, this.speed * dt, 0);
  }
}

interface Hooks {
  add(entity: Entity, data: object): unknown;
  update?(component: unknown, data: object): void;
  remove?(component: unknown): void;
}
/** The scene of tests that need no name for it. */
const MAIN = 'scenes/Main.scene.json';
const OWN: ComponentDescription = { type: 'network-object', property: 'network' };
interface NewEntities {
  kind: 'scene' | 'prefab';
  path: string | null;
  root: Entity;
  objects: SceneObject[];
  entities: Map<string, Entity>;
}

export const bodyOf = (entity: Entity): FakeBody =>
  (entity as unknown as { physics: FakeBody }).physics;

/**
 * As much of a game as this package needs, in the order in which Easel does things: entities, bodies,
 * components of packages, listeners, and then scripts.
 */
export class FakeGame {
  private readonly components: { about: ComponentDescription; hooks: Hooks }[] = [];
  private readonly bodies: FakeBody[] = [];
  private readonly paths = new WeakMap<object, string>();
  private readonly listeners: ((added: NewEntities) => void)[] = [];
  private readonly providers: Parameters<NetworkGame['onLoadScene']>[0][] = [];
  /** The scenes that are there or being loaded, by their paths. */
  private readonly scenes = new Map<string, Promise<Entity>>();
  /** What the loading screen did, in order. */
  readonly shown: string[] = [];
  /** Seconds since the last step of physics. */
  private elapsed = 0;

  /** @param settings Those of the game, in `public/game-settings.json`. */
  constructor(
    private readonly app: Application,
    private readonly settings = { tickRate: 60 },
  ) {
    this.start(setup, [OWN]);
    // Packages start before physics.
    const physics = { tickRate: settings.tickRate };
    Object.assign(app, { physics });
    app.on('update', (dt: number) => {
      this.elapsed += dt;
      const step = 1 / physics.tickRate;
      // A frame of 1/60 of a second is one step or half of one, however exact that is.
      while (this.elapsed > step - 1e-9) {
        this.elapsed -= step;
        app.fire('physics:step', step);
        this.bodies.forEach((body) => body.step(step));
      }
      app.fire('physics:frame', Math.max(this.elapsed / step, 0), dt);
    });
  }

  /** What physics takes now, which a server can change. */
  get tickRate(): number {
    return (this.app as unknown as { physics: { tickRate: number } }).physics.tickRate;
  }

  /** Runs the code of a package that begins with the game. */
  start(setup: (app: Application, game: never) => void, types: ComponentDescription[]): void {
    const { app } = this;
    const game = {
      settings: this.settings,
      ...{ loadPrefab: this.loadPrefab, addPrefab: this.addPrefab, loadScene: this.loadPrefab },
      ...{ addScene: this.addFile, findScene: this.findScene },
      onLoadScene: (listener: (typeof this.providers)[number]) =>
        void this.providers.push(listener),
      showLoading: (path: string) => {
        this.shown.push(`show ${path}`);
        return () => void this.shown.push(`hide ${path}`);
      },
      addToApp: (name: string, value: unknown) => Object.assign(app, { [name]: value }),
      addComponent: (type: string, hooks: Hooks) => {
        const about = types.find((one) => one.type === type);
        if (about) this.components.push({ about, hooks });
      },
      onEntities: (listener: (added: NewEntities) => void) => void this.listeners.push(listener),
    };
    setup(app, game as never);
  }

  readonly loadPrefab = async (path: string): Promise<object> => {
    const response = await fetch(path);
    if (!response.ok) throw new Error(`Could not load ${path}: ${response.status}`);
    const prefab = (await response.json()) as object;
    this.paths.set(prefab, path);
    return prefab;
  };

  readonly addPrefab: NetworkGame['addPrefab'] = async (prefab, { position, prepare }) => {
    const { objects } = prefab as { objects: SceneObject[] };
    const { root, entities } = this.create(objects);
    const [entity] = root.children as [Entity];
    entity.setLocalPosition(position);
    await Promise.resolve(); // files of the prefab load
    this.addComponents(objects, entities);
    prepare(entity);
    const path = this.paths.get(prefab) ?? null;
    this.report({ kind: 'prefab', path, root: entity, objects, entities });
    entity.reparent(this.app.root);
    root.destroy();
    return entity;
  };

  /** What scripts of the game use, with a path. */
  async loadScene(path: string): Promise<Entity> {
    for (const provider of this.providers) {
      const root = provider(path);
      if (root) return root;
    }
    return this.track(path, (async () => this.addFile(await this.loadPrefab(path)))());
  }

  readonly findScene: NetworkGame['findScene'] = (path) => this.scenes.get(path) ?? null;

  readonly addFile: NetworkGame['addScene'] = (scene, { prepare } = {}) => {
    const path = this.paths.get(scene) ?? null;
    const { objects } = scene as { objects: SceneObject[] };
    const add = async (): Promise<Entity> => {
      await Promise.resolve(); // its files load
      const { root, entities } = this.create(objects);
      this.addComponents(objects, entities);
      try {
        await prepare?.(root);
      } catch (error) {
        root.destroy();
        throw error;
      }
      this.report({ kind: 'scene', path, objects, entities, root });
      root.enabled = true;
      return root;
    };
    return this.track(path, add());
  };

  private track(path: string | null, loading: Promise<Entity>): Promise<Entity> {
    if (path === null) return loading;
    const forget = (): void => {
      if (this.scenes.get(path) === loading) this.scenes.delete(path);
    };
    this.scenes.set(path, loading);
    loading.then((root) => root.once('destroy', forget), forget);
    return loading;
  }

  /** The last entity with a name. */
  find(name: string): Entity {
    return this.app.root.find('name', name).at(-1) as Entity;
  }

  /** @param root The scene that someone adds the objects to in Easel during Play. */
  addScene(objects: SceneObject[], root?: Entity, path: string | null = MAIN): Entity {
    const added = this.create(objects);
    this.addComponents(objects, added.entities);
    const { entities } = added;
    this.report({ kind: 'scene', path, objects, entities, root: root ?? added.root });
    added.root.enabled = true;
    if (!root) void this.track(path, Promise.resolve(added.root));
    return added.root;
  }

  private create(objects: SceneObject[]): { root: Entity; entities: Map<string, Entity> } {
    const root = new Entity('Root', this.app);
    root.enabled = false;
    this.app.root.addChild(root);
    const entities = new Map<string, Entity>();
    for (const { id, parent } of objects) {
      const entity = new Entity(id, this.app);
      entities.set(id, entity);
      (entities.get(parent ?? '') ?? root).addChild(entity);
    }
    for (const { id, components } of objects) {
      const entity = entities.get(id)!;
      for (const { type, ...data } of components) {
        if (type === 'transform') {
          const [x, y, z] = data['position'] as [number, number, number];
          entity.setPosition(x, y, z);
          const [pitch, yaw, roll] = (data['rotation'] ?? [0, 0, 0]) as [number, number, number];
          entity.setEulerAngles(pitch, yaw, roll);
        }
        if (type === 'rigidbody') {
          const body = new FakeBody(entity, 9.81 * ((data['gravityScale'] as number) ?? 1));
          this.bodies.push(body);
          Object.assign(entity, { physics: body });
        }
        if (type.startsWith('script:')) {
          if (!entity.script) entity.addComponent('script');
          const { attributes } = data as { attributes?: object };
          entity.script!.create(type.slice('script:'.length), { attributes });
        }
      }
    }
    return { root, entities };
  }

  private addComponents(objects: SceneObject[], entities: Map<string, Entity>): void {
    for (const { id, components } of objects) {
      const entity = entities.get(id)!;
      for (const { about, hooks } of this.components) {
        const { type, property, fields = [] } = about;
        const data = components.find((component) => component.type === type);
        if (!data || data.enabled === false) continue;
        const named = {
          entity: (id: string) => entities.get(id) ?? null,
          asset: (name: string) => ({ name }),
        };
        const values = about === OWN ? data : fieldsOf(fields, data, named);
        Object.assign(entity, { [property]: hooks.add(entity, values) });
        entity.once('destroy', () => this.removeComponent(entity, type));
      }
      if (bodyOf(entity)) this.app.fire('physics:body', entity, bodyOf(entity));
    }
  }

  componentOf(type = OWN.type): { about: ComponentDescription; hooks: Hooks } {
    return this.components.find(({ about }) => about.type === type)!;
  }

  /** As Easel does when the entity goes, or the component during Play. */
  removeComponent(entity: Entity, type = OWN.type): void {
    const { about, hooks } = this.componentOf(type);
    const components = entity as unknown as Record<string, unknown>;
    const component = components[about.property];
    delete components[about.property];
    hooks.remove?.(component);
  }

  private report(added: NewEntities): void {
    for (const listener of this.listeners) listener(added);
  }
}
