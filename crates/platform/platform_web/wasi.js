// Workers start at different times. Capture each origin once, since repeated
// reads in WebKit can make even a monotonic timestamp go backwards.
const timeOrigin = performance.timeOrigin;
export const nowMs = () => timeOrigin + performance.now();

// WASI preview 1 services used by Rust std in a dedicated Worker. There are no
// preopened directories, environment variables or inherited socket descriptors.
export function wasiImports(memory, counters, send) {
  const bytes = () => new Uint8Array(memory.buffer);
  const view = () => new DataView(memory.buffer);
  const decoder = new TextDecoder();
  const sleeper = new Int32Array(new SharedArrayBuffer(4));
  const clock = id => id === 0 ? BigInt(Date.now()) * 1000000n :
    BigInt(Math.floor(nowMs() * 1000000));
  function emptySizes(count, size) {
    view().setUint32(count, 0, true);
    view().setUint32(size, 0, true);
    return 0;
  }
  const badFd = () => 8;
  return {
    env: {
      memory,
      // POSIX tm_gmtoff is seconds east of UTC. Date reports minutes west.
      localtime_offset(seconds) {
        return -new Date(seconds * 1000).getTimezoneOffset() * 60;
      },
    },
    wasi: {
      'thread-spawn'(arg) {
        const tid = Atomics.add(counters, 0, 1);
        send({ type: 'spawn', tid, arg });
        return tid;
      }
    },
    wasi_snapshot_preview1: {
      args_sizes_get: emptySizes,
      args_get: () => 0,
      environ_sizes_get: emptySizes,
      environ_get: () => 0,
      // The independent DevTools reactor still imports the Preview 1 clock.
      // The browser reactor handles this call in platform_web/src/clock.rs.
      clock_time_get(id, precision, ptr) {
        if (id !== 0 && id !== 1) return 58;
        view().setBigUint64(ptr, clock(id), true);
        return 0;
      },
      random_get(ptr, length) {
        for (let i = 0; i < length; i += 65536) {
          const chunk = new Uint8Array(Math.min(65536, length - i));
          bytes().set(crypto.getRandomValues(chunk), ptr + i);
        }
        return 0;
      },
      fd_write(fd, iov, count, out) {
        if (fd !== 1 && fd !== 2) return badFd();
        const v = view();
        let total = 0;
        let text = '';
        for (let i = 0; i < count; i++, iov += 8) {
          const p = v.getUint32(iov, true), length = v.getUint32(iov + 4, true);
          text += decoder.decode(bytes().slice(p, p + length));
          total += length;
        }
        v.setUint32(out, total, true);
        send({ type: 'log', fd, text });
        return 0;
      },
      fd_prestat_get: badFd, fd_prestat_dir_name: badFd, fd_read: badFd,
      fd_seek: badFd, fd_close: badFd, fd_filestat_get: badFd,
      sock_accept: badFd, fd_sync: badFd, fd_filestat_set_size: badFd, fd_filestat_set_times: badFd,
      fd_readdir: badFd, path_open: badFd, path_filestat_get: badFd,
      path_create_directory: badFd, path_unlink_file: badFd,
      path_remove_directory: badFd, path_rename: badFd, path_readlink: badFd,
      fd_fdstat_get(fd, ptr) {
        if (fd !== 1 && fd !== 2) return badFd();
        bytes().fill(0, ptr, ptr + 24);
        view().setUint8(ptr, 2); // character device
        view().setBigUint64(ptr + 8, 64n, true); // FD_WRITE
        return 0;
      },
      poll_oneoff(input, output, count, written) {
        const v = view();
        if (count !== 1 || v.getUint8(input + 8) !== 0) return 58;
        const id = v.getUint32(input + 16, true);
        const timeout = v.getBigUint64(input + 24, true);
        const absolute = v.getUint16(input + 40, true) & 1;
        const end = absolute ? timeout : clock(id) + timeout;
        for (;;) {
          const remaining = Number(end - clock(id)) / 1e6;
          if (remaining <= 0) break;
          Atomics.wait(sleeper, 0, 0, remaining);
        }
        bytes().fill(0, output, output + 32);
        v.setBigUint64(output, v.getBigUint64(input, true), true);
        v.setUint32(written, 1, true);
        return 0;
      },
      sched_yield() { Atomics.wait(sleeper, 0, 0, 0); return 0; },
      proc_exit(code) { throw new Error(`WASI process exited with status ${code}`); },
    },
  };
}
