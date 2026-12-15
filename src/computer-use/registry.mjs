/** Owns the single active desktop provider slot for this runtime. */
export class ComputerUseRegistry {
  #registration;

  get providerName() {
    return this.#registration?.name ?? null;
  }

  get provider() {
    return this.#registration?.provider ?? null;
  }

  get registered() {
    return this.#registration !== undefined;
  }

  register(name, provider) {
    const providerName = String(name ?? '').trim();
    if (!providerName) throw new TypeError('provider name must be a non-empty string');
    if (this.#registration) {
      throw new Error(`computer use provider "${this.#registration.name}" is already registered`);
    }

    const token = Symbol(providerName);
    const registration = { name: providerName, provider, token, disposePromise: null, disposed: false };
    this.#registration = registration;

    const dispose = () => {
      if (registration.disposed) return Promise.resolve();
      if (registration.disposePromise) return registration.disposePromise;
      registration.disposePromise = (async () => {
        // Keep the slot reserved while the provider shuts down so another
        // provider cannot overlap its tools or still-running desktop work.
        await provider?.dispose?.();
        if (this.#registration?.token === token) this.#registration = undefined;
        registration.disposed = true;
      })().catch((error) => {
        // A failed shutdown remains fail-closed and may be retried by the owner.
        registration.disposePromise = null;
        throw error;
      });
      return registration.disposePromise;
    };

    return Object.freeze({ providerName, dispose });
  }
}

export function createComputerUseRegistry() {
  return new ComputerUseRegistry();
}
