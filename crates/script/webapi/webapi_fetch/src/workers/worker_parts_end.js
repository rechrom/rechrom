// The end of the worker bootstrap parts: the shared helpers leave the global
// before any worker script runs.
delete globalThis.__workerInternals;
// The realm's structured-serialization hook registration (the worker's
// Blob / File / DOMException and SubtleCrypto's CryptoKey are registered).
delete globalThis.__structuredCloneHooks;
