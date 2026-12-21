// The end of the worker bootstrap parts: the shared helpers leave the global
// before any worker script runs.
delete globalThis.__workerInternals;
