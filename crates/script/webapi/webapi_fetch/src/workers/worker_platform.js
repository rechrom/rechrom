// The worker realm's Prioritized Task Scheduling (core/scheduler:
// dom_scheduler.cc, dom_task.cc, dom_task_continuation.cc,
// dom_task_signal.cc, dom_task_controller.cc, task_priority_change_event.cc),
// Web Locks (modules/locks: lock_manager.cc, lock.cc), Permissions
// (modules/permissions: permissions.cc, permission_status.cc) and
// StorageManager (modules/quota: storage_manager.cc) part of the bootstrap
// (see worker_global_scope.js `__workerInternals`), at 6c1d401f.
//
// The [Exposed=(Window,Worker)] interfaces over `__workerPlatform(operation,
// ...)` (`workers::worker_platform`): scheduler tasks go to the worker
// loop's web scheduling task queues (selected by TaskPriority, then
// EnqueueOrder), lock requests join the process-wide lock table the Windows
// of the same origin use, and every reply settles in a later worker task.
// WorkerGlobalScope.scheduler (WindowOrWorkerGlobalScope) and
// WorkerNavigator.locks / permissions / storage (NavigatorLocks,
// WorkerNavigatorPermissions, NavigatorStorageQuota) are installed here;
// locks and storage are [SecureContext]. WorkerNavigator has no
// userActivation (navigator_user_activation.idl is [Exposed=Window]).
(() => {
  'use strict';
  const global = globalThis;
  const I = global.__workerInternals;
  const native = global.__workerPlatform;
  delete global.__workerPlatform;
  const {
    exposeGlobal, illegalConstructor, required, DOMException, Event, EventTarget,
    st, dispatch, defineEventHandler, info, AbortSignal, AbortController, signalState,
    createDependentSignal, WorkerGlobalScope, WorkerNavigator,
  } = I;
  const promiseThen = Promise.prototype.then;
  // A native answer; a DOMException record ({exceptionName, message}) is
  // thrown as the DOMException.
  const call = (...args) => {
    const result = native(...args);
    if (result !== null && typeof result === 'object' && typeof result.exceptionName === 'string') {
      throw new DOMException(result.message, result.exceptionName);
    }
    return result;
  };
  const weak = (object) => (typeof WeakRef === 'function' ? new WeakRef(object) : { deref: () => object });
  const removeAlgorithm = (signal, algorithm) => {
    const state = signalState.get(signal);
    if (!state) return;
    const index = state.algorithms.indexOf(algorithm);
    if (index >= 0) state.algorithms.splice(index, 1);
  };
  const defineGetter = (prototype, name, get) =>
    Object.defineProperty(prototype, name, { get, enumerable: true, configurable: true });

  // ---- core/scheduler ----
  // WebSchedulingPriority's order: 0 user-blocking, 1 user-visible, 2
  // background (web_scheduling_priority.h).
  const PRIORITIES = ['user-blocking', 'user-visible', 'background'];
  const DEFAULT_PRIORITY = 'user-visible';
  const rankOf = (priority) => PRIORITIES.indexOf(priority);
  const priorityValue = (value, context) => {
    const text = String(value);
    if (!PRIORITIES.includes(text)) {
      throw new TypeError(`${context}: The provided value '${text}' is not a valid enum value of type TaskPriority.`);
    }
    return text;
  };
  // [EnforceRange] unsigned long long.
  const enforceRange = (value, context) => {
    const number = Number(value);
    if (!Number.isFinite(number)) {
      throw new TypeError(`${context}: Value is not of type 'unsigned long long'.`);
    }
    const integer = Math.trunc(number);
    if (integer < 0 || integer > Number.MAX_SAFE_INTEGER) {
      throw new TypeError(`${context}: Value is outside the 'unsigned long long' value range.`);
    }
    return integer;
  };

  // TaskPriorityChangeEvent (task_priority_change_event.cc).
  class TaskPriorityChangeEvent extends Event {
    constructor(type, init) {
      required('TaskPriorityChangeEvent', 'constructor', 2, arguments);
      const context = "Failed to construct 'TaskPriorityChangeEvent'";
      if (init === null || typeof init !== 'object' || init.previousPriority === undefined) {
        throw new TypeError(`${context}: Failed to read the 'previousPriority' property from 'TaskPriorityChangeEventInit': Required member is undefined.`);
      }
      const previous = priorityValue(init.previousPriority,
        `${context}: Failed to read the 'previousPriority' property from 'TaskPriorityChangeEventInit'`);
      super(type, init);
      st(this).previousPriority = previous;
    }
    get previousPriority() {
      const state = st(this);
      if (!('previousPriority' in state)) throw new TypeError('Illegal invocation');
      return state.previousPriority;
    }
  }

  // DOMTaskSignal: an AbortSignal (its abort half in `signalState`) with a
  // priority, its priority composition (settled: a fixed priority, or a
  // dependent signal whose source's priority is fixed) and its web
  // scheduling queues once a task was posted with it.
  const taskSignalState = new WeakMap();
  const taskSignalOf = (signal) => {
    const state = taskSignalState.get(signal);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  function makeTaskSignal(signal, priority, settled) {
    Object.setPrototypeOf(signal, TaskSignal.prototype);
    taskSignalState.set(signal, { priority, changing: false, settled, dependents: [], queues: null });
    return signal;
  }
  // DOMTaskSignal::SignalPriorityChange: the new priority (the signal's
  // queues follow it, DOMScheduler::OnPriorityChange), a `prioritychange`
  // event with the previous priority, then the dependent signals.
  function signalPriorityChange(signal, priority) {
    const state = taskSignalOf(signal);
    if (state.changing) {
      throw new DOMException('Cannot change priority when a prioritychange event is in progress.', 'NotAllowedError');
    }
    if (state.priority === priority) return;
    state.changing = true;
    try {
      const previous = state.priority;
      state.priority = priority;
      if (state.queues) {
        for (const queue of state.queues) native('schedulerSetPriority', queue, rankOf(priority));
      }
      const event = new TaskPriorityChangeEvent('prioritychange', { previousPriority: previous });
      st(event).trusted = true;
      dispatch(signal, event);
      for (const reference of state.dependents.slice()) {
        const dependent = reference.deref();
        if (dependent) signalPriorityChange(dependent, priority);
      }
    } finally {
      state.changing = false;
    }
  }
  class TaskSignal extends AbortSignal {
    constructor() { super(); illegalConstructor(); }
    // DOMTaskSignal::any: a composite AbortSignal whose priority follows
    // the init's TaskSignal, or is the init's fixed priority.
    static any(signals, init = undefined) {
      required('TaskSignal', 'any', 1, arguments);
      const context = "Failed to execute 'any' on 'TaskSignal'";
      const sources = Array.from(signals);
      sources.forEach((source, index) => {
        if (!signalState.has(source)) {
          throw new TypeError(`${context}: Failed to convert value to 'AbortSignal' at index ${index}.`);
        }
      });
      const options = init === undefined || init === null ? {} : init;
      let prioritySource = null;
      let priority = DEFAULT_PRIORITY;
      if (options.priority !== undefined) {
        if (taskSignalState.has(options.priority)) {
          prioritySource = options.priority;
          priority = taskSignalState.get(prioritySource).priority;
        } else {
          priority = priorityValue(options.priority, `${context}: Failed to read the 'priority' property from 'TaskSignalAnyInit'`);
        }
      }
      const sourceState = prioritySource && taskSignalState.get(prioritySource);
      const signal = makeTaskSignal(createDependentSignal(sources), priority, !sourceState || sourceState.settled);
      if (sourceState && !sourceState.settled) sourceState.dependents.push(weak(signal));
      return signal;
    }
    get priority() { return taskSignalOf(this).priority; }
  }
  defineEventHandler(TaskSignal.prototype, 'onprioritychange');

  // DOMTaskController: an AbortController whose signal is a TaskSignal.
  const controllerSignal = Object.getOwnPropertyDescriptor(AbortController.prototype, 'signal').get;
  const taskControllers = new WeakSet();
  class TaskController extends AbortController {
    constructor(init = undefined) {
      const options = init === undefined || init === null ? {} : init;
      const priority = options.priority === undefined
        ? DEFAULT_PRIORITY
        : priorityValue(options.priority, "Failed to construct 'TaskController': Failed to read the 'priority' property from 'TaskControllerInit'");
      super();
      makeTaskSignal(Reflect.apply(controllerSignal, this, []), priority, false);
      taskControllers.add(this);
    }
    setPriority(priority) {
      if (!taskControllers.has(this)) throw new TypeError('Illegal invocation');
      required('TaskController', 'setPriority', 1, arguments);
      const value = priorityValue(priority, "Failed to execute 'setPriority' on 'TaskController'");
      signalPriorityChange(Reflect.apply(controllerSignal, this, []), value);
    }
  }

  // The web scheduling task queues (DOMScheduler::GetTaskQueue): one per
  // fixed priority and queue type, and one pair per TaskSignal, released
  // with the signal.
  const fixedQueues = new Map();
  const fixedQueue = (priority, continuation) => {
    const key = `${priority}/${continuation}`;
    let id = fixedQueues.get(key);
    if (id === undefined) {
      id = native('schedulerQueue', rankOf(priority), continuation);
      fixedQueues.set(key, id);
    }
    return id;
  };
  const queueRegistry = typeof FinalizationRegistry === 'function'
    ? new FinalizationRegistry((ids) => { for (const id of ids) native('schedulerReleaseQueue', id); })
    : null;
  const signalQueue = (signal, continuation) => {
    const state = taskSignalState.get(signal);
    if (!state.queues) {
      const rank = rankOf(state.priority);
      state.queues = [native('schedulerQueue', rank, false), native('schedulerQueue', rank, true)];
      if (queueRegistry) queueRegistry.register(signal, state.queues.slice());
    }
    return state.queues[continuation ? 1 : 0];
  };
  // A priority source: a fixed priority, or a TaskSignal whose priority
  // may change.
  const queueFor = (source, continuation) =>
    source.signal ? signalQueue(source.signal, continuation) : fixedQueue(source.priority, continuation);

  class Scheduler {
    constructor() { illegalConstructor(); }
    // DOMScheduler::postTask.
    postTask(callback, options = undefined) {
      try {
        if (this !== scheduler) throw new TypeError('Illegal invocation');
        required('Scheduler', 'postTask', 1, arguments);
        const context = "Failed to execute 'postTask' on 'Scheduler'";
        if (typeof callback !== 'function') {
          throw new TypeError(`${context}: The callback provided as parameter 1 is not a function.`);
        }
        const opts = options === undefined || options === null ? {} : options;
        // SchedulerPostTaskOptions members, in order: delay, priority, signal.
        const delay = opts.delay === undefined
          ? 0
          : enforceRange(opts.delay, `${context}: Failed to read the 'delay' property from 'SchedulerPostTaskOptions'`);
        const priority = opts.priority === undefined
          ? undefined
          : priorityValue(opts.priority, `${context}: Failed to read the 'priority' property from 'SchedulerPostTaskOptions'`);
        let signal = null;
        if (opts.signal !== undefined) {
          signal = opts.signal;
          if (!signalState.has(signal)) {
            throw new TypeError(`${context}: Failed to read the 'signal' property from 'SchedulerPostTaskOptions': Failed to convert value to 'AbortSignal'.`);
          }
        }
        if (signal && signalState.get(signal).aborted) {
          return Promise.reject(signalState.get(signal).reason);
        }
        // The priority option overrides the signal for priority.
        let prioritySource;
        if (priority !== undefined) {
          prioritySource = { priority, signal: null };
        } else if (signal && taskSignalState.has(signal)) {
          const state = taskSignalState.get(signal);
          prioritySource = state.settled ? { priority: state.priority, signal: null } : { priority: null, signal };
        } else {
          prioritySource = { priority: DEFAULT_PRIORITY, signal: null };
        }
        return postDOMTask(callback, signal, prioritySource, delay);
      } catch (error) {
        return Promise.reject(error);
      }
    }
    // DOMScheduler::yield: a continuation inheriting the running postTask
    // task's abort and priority sources (its SchedulerTaskContext).
    yield() {
      try {
        if (this !== scheduler) throw new TypeError('Illegal invocation');
        const current = native('schedulerCurrent');
        const inherited = typeof current === 'function' ? current() : null;
        const abortSource = inherited ? inherited.abortSource : null;
        if (abortSource && signalState.get(abortSource).aborted) {
          return Promise.reject(signalState.get(abortSource).reason);
        }
        const prioritySource = inherited ? inherited.prioritySource : { priority: DEFAULT_PRIORITY, signal: null };
        return new Promise((resolve, reject) => {
          const task = { state: 'notStarted', id: 0, abort: null };
          // DOMTaskContinuation::Invoke.
          const run = () => {
            if (task.state !== 'notStarted') return;
            task.state = 'finished';
            if (task.abort) removeAlgorithm(abortSource, task.abort);
            resolve();
          };
          task.id = native('schedulerPost', queueFor(prioritySource, true), 0, run,
            inherited ? () => inherited : undefined);
          if (abortSource) {
            // DOMTaskContinuation::OnAbort.
            task.abort = () => {
              if (task.state !== 'notStarted') return;
              task.state = 'finished';
              native('schedulerCancel', task.id);
              reject(signalState.get(abortSource).reason);
            };
            signalState.get(abortSource).algorithms.push(task.abort);
          }
        });
      } catch (error) {
        return Promise.reject(error);
      }
    }
  }
  // DOMTask: the callback runs in its task (its result resolves the
  // promise, its exception rejects it); an abort before it ran cancels the
  // task and rejects, one while it runs rejects, one after it finished does
  // nothing.
  function postDOMTask(callback, abortSource, prioritySource, delay) {
    return new Promise((resolve, reject) => {
      const context = { abortSource, prioritySource };
      const task = { state: 'notStarted', id: 0, abort: null };
      const finish = () => {
        task.state = 'finished';
        if (task.abort) removeAlgorithm(abortSource, task.abort);
      };
      const run = () => {
        if (task.state !== 'notStarted') return;
        task.state = 'running';
        let result;
        try {
          result = Reflect.apply(callback, undefined, []);
        } catch (error) {
          const running = task.state === 'running';
          finish();
          if (running) reject(error);
          return;
        }
        const running = task.state === 'running';
        finish();
        if (running) resolve(result);
      };
      task.id = native('schedulerPost', queueFor(prioritySource, false), delay, run, () => context);
      if (abortSource) {
        task.abort = () => {
          if (task.state === 'finished') return;
          if (task.state === 'notStarted') native('schedulerCancel', task.id);
          task.state = 'finished';
          reject(signalState.get(abortSource).reason);
        };
        signalState.get(abortSource).algorithms.push(task.abort);
      }
    });
  }
  const scheduler = Object.create(Scheduler.prototype);

  // ---- modules/locks ----
  const lockState = new WeakMap();
  const lockOf = (lock) => {
    const state = lockState.get(lock);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  class Lock {
    constructor() { illegalConstructor(); }
    get name() { return lockOf(this).name; }
    get mode() { return lockOf(this).mode; }
  }
  class LockManager {
    constructor() { illegalConstructor(); }
    // LockManager::request(name, [options,] callback).
    request(name, ...rest) {
      try {
        if (this !== locks) throw new TypeError('Illegal invocation');
        required('LockManager', 'request', 2, arguments);
        const context = "Failed to execute 'request' on 'LockManager'";
        const withOptions = arguments.length >= 3;
        const callback = withOptions ? rest[1] : rest[0];
        const lockName = String(name);
        const options = withOptions && rest[0] !== undefined && rest[0] !== null ? rest[0] : {};
        // LockOptions members, in order: ifAvailable, mode, signal, steal.
        const ifAvailable = !!options.ifAvailable;
        const mode = options.mode === undefined ? 'exclusive' : String(options.mode);
        if (mode !== 'exclusive' && mode !== 'shared') {
          throw new TypeError(`${context}: Failed to read the 'mode' property from 'LockOptions': The provided value '${mode}' is not a valid enum value of type LockMode.`);
        }
        let signal = null;
        if (options.signal !== undefined) {
          signal = options.signal;
          if (!signalState.has(signal)) {
            throw new TypeError(`${context}: Failed to read the 'signal' property from 'LockOptions': Failed to convert value to 'AbortSignal'.`);
          }
        }
        const steal = !!options.steal;
        if (typeof callback !== 'function') {
          throw new TypeError(`${context}: The callback provided as parameter ${withOptions ? 3 : 2} is not a function.`);
        }
        const aborted = signal !== null && signalState.get(signal).aborted;
        return new Promise((resolve, reject) => {
          const request = { id: 0, abort: null };
          // The table's answers, each in its own worker task
          // (LockRequestImpl::Granted / Failed, Lock::OnConnectionError).
          const answer = (kind) => {
            if (kind === 'granted') {
              if (request.abort) removeAlgorithm(signal, request.abort);
              const lock = Object.create(Lock.prototype);
              lockState.set(lock, { name: lockName, mode });
              let held;
              try {
                held = Promise.resolve(callback(lock));
              } catch (error) {
                held = Promise.reject(error);
              }
              // Lock::HoldUntil: released when the callback's result settles.
              Reflect.apply(promiseThen, held, [
                (value) => { if (native('lockRelease', request.id)) resolve(value); },
                (error) => { if (native('lockRelease', request.id)) reject(error); },
              ]);
            } else if (kind === 'failed') {
              // ifAvailable and not available: the callback with null.
              try {
                resolve(callback(null));
              } catch (error) {
                reject(error);
              }
            } else if (kind === 'broken') {
              reject(new DOMException("Lock broken by another request with the 'steal' option.", 'AbortError'));
            }
          };
          const id = call('lockRequest', lockName, mode === 'exclusive', ifAvailable, steal, signal !== null, aborted, answer);
          if (id < 0) {
            reject(signalState.get(signal).reason);
            return;
          }
          request.id = id;
          if (signal) {
            // LockRequestImpl::Abort.
            request.abort = () => {
              if (native('lockAbort', request.id)) reject(signalState.get(signal).reason);
            };
            signalState.get(signal).algorithms.push(request.abort);
          }
        });
      } catch (error) {
        return Promise.reject(error);
      }
    }
    // LockManager::query.
    query() {
      try {
        if (this !== locks) throw new TypeError('Illegal invocation');
        return new Promise((resolve) => { call('lockQuery', (snapshot) => resolve(snapshot)); });
      } catch (error) {
        return Promise.reject(error);
      }
    }
  }
  const locks = Object.create(LockManager.prototype);

  // ---- modules/permissions ----
  const permissionState = new WeakMap();
  const permissionOf = (status) => {
    const state = permissionState.get(status);
    if (!state) throw new TypeError('Illegal invocation');
    return state;
  };
  class PermissionStatus extends EventTarget {
    constructor() { super(); illegalConstructor(); }
    get name() { return permissionOf(this).name; }
    get state() { return permissionOf(this).state; }
  }
  defineEventHandler(PermissionStatus.prototype, 'onchange');
  class Permissions {
    constructor() { illegalConstructor(); }
    // Permissions::query: a new PermissionStatus in the permission
    // service's reply task.
    query(permissionDesc) {
      try {
        if (this !== permissions) throw new TypeError('Illegal invocation');
        required('Permissions', 'query', 1, arguments);
        return new Promise((resolve) => {
          call('permissionsQuery', permissionDesc, (name, state) => {
            const status = Object.create(PermissionStatus.prototype);
            permissionState.set(status, { name, state });
            resolve(status);
          });
        });
      } catch (error) {
        return Promise.reject(error);
      }
    }
  }
  const permissions = Object.create(Permissions.prototype);

  // ---- modules/quota (StorageManager; persist() is [Exposed=Window]) ----
  class StorageManager {
    constructor() { illegalConstructor(); }
    persisted() { return storageCall(this, 'persisted'); }
    estimate() { return storageCall(this, 'estimate'); }
    getDirectory() { return storageCall(this, 'getDirectory'); }
  }
  function storageCall(receiver, member) {
    try {
      if (receiver !== storage) throw new TypeError('Illegal invocation');
      return new Promise((resolve, reject) => {
        call('storage', member, resolve, (record) => reject(new DOMException(record.message, record.exceptionName)));
      });
    } catch (error) {
      return Promise.reject(error);
    }
  }
  const storage = Object.create(StorageManager.prototype);

  // WindowOrWorkerGlobalScope.scheduler and the WorkerNavigator members.
  const schedulerGetter = () => scheduler;
  defineGetter(WorkerGlobalScope.prototype, 'scheduler', schedulerGetter);
  if (!(global instanceof WorkerGlobalScope)) {
    // A global whose [[Prototype]] is fixed holds the members itself.
    defineGetter(global, 'scheduler', schedulerGetter);
  }
  defineGetter(WorkerNavigator.prototype, 'permissions', () => permissions);
  const interfaces = {
    Scheduler, TaskController, TaskSignal, TaskPriorityChangeEvent, Permissions, PermissionStatus,
  };
  if (info.secure) {
    defineGetter(WorkerNavigator.prototype, 'locks', () => locks);
    defineGetter(WorkerNavigator.prototype, 'storage', () => storage);
    Object.assign(interfaces, { LockManager, Lock, StorageManager });
  }
  for (const [name, value] of Object.entries(interfaces)) {
    exposeGlobal(name, value);
  }
})();
