import { Entity, type Application, type Quat, type Vec3 } from 'playcanvas';
import { setup } from '../game/index.js';
import type { NetworkGame } from '../index.js';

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
  /** What scripts of the game use to move it. */
  readonly body = {
    linvel: () => ({ x: 0, y: this.speed, z: 0 }),
    setLinvel: ({ y }: { y: number }) => void (this.speed = y),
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
  update(component: unknown, data: object): void;
  remove(component: unknown): void;
}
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
export class FakeGame implements NetworkGame {
  hooks!: Hooks;
  private readonly bodies: FakeBody[] = [];
  private readonly paths = new WeakMap<object, string>();
  private readonly listeners: ((added: NewEntities) => void)[] = [];

  constructor(private readonly app: Application) {
    setup(app, {
      ...{ loadPrefab: this.loadPrefab, addPrefab: this.addPrefab },
      addToApp: (name: string, value: unknown) => Object.assign(app, { [name]: value }),
      addComponent: (type: string, hooks: Hooks) => {
        if (type === 'network-object') this.hooks = hooks;
      },
      onEntities: (listener: (added: NewEntities) => void) => void this.listeners.push(listener),
    });
    app.on('update', (dt: number) => {
      app.fire('physics:step', dt);
      this.bodies.forEach((body) => body.step(dt));
      app.fire('physics:frame', 0, dt);
    });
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

  /** The last entity with a name. */
  find(name: string): Entity {
    return this.app.root.find('name', name).at(-1) as Entity;
  }

  /** @param root The scene that someone adds the objects to in Easel during Play. */
  addScene(objects: SceneObject[], root?: Entity, path: string | null = null): Entity {
    const added = this.create(objects);
    this.addComponents(objects, added.entities);
    const { entities } = added;
    this.report({ kind: 'scene', path, objects, entities, root: root ?? added.root });
    added.root.enabled = true;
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
      const data = components.find(({ type }) => type === 'network-object');
      if (data && data.enabled !== false) {
        const component = this.hooks.add(entity, data);
        Object.assign(entity, { network: component });
        entity.once('destroy', () => this.removeComponent(entity));
      }
      if (bodyOf(entity)) this.app.fire('physics:body', entity, bodyOf(entity));
    }
  }

  /** As Easel does when the entity goes, or the component during Play. */
  removeComponent(entity: Entity): void {
    const { network } = entity;
    delete entity.network;
    this.hooks.remove(network);
  }

  private report(added: NewEntities): void {
    for (const listener of this.listeners) listener(added);
  }
}
