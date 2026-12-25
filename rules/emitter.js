/** Events for rules, with the functions of PlayCanvas. Those of scripts that are gone hear nothing. */
export class Emitter {
  #listeners = new Map();
  #rules;

  constructor(rules) {
    this.#rules = rules;
  }

  on(event, listener, scope = this) {
    if (typeof listener !== 'function') throw new Error(`“${event}” needs a function to call.`);
    if (!this.#listeners.has(event)) this.#listeners.set(event, []);
    this.#listeners.get(event).push({ listener, scope, script: this.#rules.current });
    return this;
  }

  once(event, listener, scope = this) {
    const first = (...args) => {
      this.off(event, first);
      listener.apply(scope, args);
    };
    return this.on(event, first, scope);
  }

  /** Without a listener, all of the event. */
  off(event, listener) {
    const all = this.#listeners.get(event) ?? [];
    this.#listeners.set(
      event,
      all.filter((item) => listener && item.listener !== listener),
    );
    return this;
  }

  hasEvent(event) {
    return (this.#listeners.get(event)?.length ?? 0) > 0;
  }

  fire(event, ...args) {
    const all = this.#listeners.get(event);
    if (!all) return this;
    for (const { listener, scope, script } of [...all]) {
      if (script && !script.entity.network.isSpawned) this.off(event, listener);
      else this.#rules.guard(script, () => listener.apply(scope, args));
    }
    return this;
  }
}
