import { Network } from '../index.js';
import { networkSettings } from '../network-settings.js';

/** Connects the network with the game: `app.network`, `entity.network` and the bodies of objects. */
export function setup(app, game) {
  const network = new Network(app, game);
  game.addToApp('network', network);

  game.addComponent('network-object', {
    // The one it had before, if it was removed in Easel during Play.
    add: (entity, data) => entity.network ?? network.addObject(entity, networkSettings(data)),
    // The server knows the settings of the scene file, so changes count from the next Play on.
    update: () => undefined,
    // Scripts can still ask who owned an object that is gone.
    remove: (object) => {
      object.entity.network = object;
    },
  });

  // Only settings of the ready-made movement, which reads them from the file.
  game.addComponent('easel-net:walk', { add: (_, data) => data });

  const scenes = new WeakSet();
  game.onEntities((added) => {
    const { kind, path, root, objects, entities } = added;
    if (kind === 'prefab' && root.network) root.network.prefab = path;
    network.rules.add(added);
    if (kind === 'prefab') {
      if (path && root.network && !root.network.isSpawned) {
        network.prediction.addLocal(root.network, { prefab: path });
      }
      return;
    }
    // Objects that are added in Easel during Play come with the same root. No server knows them.
    if (scenes.has(root)) return;
    scenes.add(root);
    network.scenes.add(root);
    network.addSceneEntities(objects, entities, path);
  });

  // Also when Easel makes the body of a running game again.
  app.on('physics:body', (entity, body) => {
    if (entity.network?.isRemote || entity.network?.isPredicted) body.setRemote(true);
  });
}
