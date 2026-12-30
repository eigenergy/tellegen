/** Minimal WASI Preview 1 host for the compute-only reactors (AC OPF, and
 * the experimental water reactor). `label` names the reactor in errors. */

const ERRNO_SUCCESS = 0;
const ERRNO_BADF = 8;
const ERRNO_NOSYS = 52;

/** Return `false` from a JSON progress listener to stop the solve. */
export type AcOpfProgressListener = (eventJson: string) => boolean | void;

export function createAcOpfWasi(
  onOutput: (text: string) => void,
  label = "AC OPF",
) {
  let memory: WebAssembly.Memory | null = null;
  let listener: AcOpfProgressListener | undefined;
  const decoder = new TextDecoder();
  const view = () => {
    if (!memory) throw new Error(`${label} WASI memory is not bound`);
    return new DataView(memory.buffer);
  };

  // An address above 2 GiB arrives as a negative i32: `>>> 0` reads it as
  // unsigned.
  const wasi_snapshot_preview1 = {
    fd_write(fd: number, iovsPtr: number, iovsLen: number, nwritten: number) {
      const iovs = iovsPtr >>> 0;
      const data = view();
      let written = 0;
      let output = "";
      for (let index = 0; index < iovsLen; index += 1) {
        const ptr = data.getUint32(iovs + index * 8, true);
        const len = data.getUint32(iovs + index * 8 + 4, true);
        if (len > 0 && memory) {
          output += decoder.decode(new Uint8Array(memory.buffer, ptr, len));
        }
        written += len;
      }
      // The reactor sends one UTF-8 event per write. A short write
      // requests a stop. Events never go to stdout or stderr.
      if (fd === 0x7fff_fffe && listener?.(output) === false) written = 0;
      data.setUint32(nwritten >>> 0, written, true);
      if (output && (fd === 1 || fd === 2)) onOutput(output);
      return ERRNO_SUCCESS;
    },
    clock_time_get(_id: number, _precision: bigint, out: number) {
      view().setBigUint64(
        out >>> 0,
        BigInt(Math.round(performance.now() * 1e6)),
        true,
      );
      return ERRNO_SUCCESS;
    },
    clock_res_get(_id: number, out: number) {
      view().setBigUint64(out >>> 0, 1_000n, true);
      return ERRNO_SUCCESS;
    },
    random_get(buf: number, len: number) {
      if (!memory) return ERRNO_BADF;
      const bytes = new Uint8Array(memory.buffer, buf >>> 0, len);
      // Web Crypto limits one call to 65,536 bytes.
      for (let offset = 0; offset < len; offset += 65_536) {
        crypto.getRandomValues(
          bytes.subarray(offset, Math.min(len, offset + 65_536)),
        );
      }
      return ERRNO_SUCCESS;
    },
    environ_sizes_get(count: number, size: number) {
      const data = view();
      data.setUint32(count >>> 0, 0, true);
      data.setUint32(size >>> 0, 0, true);
      return ERRNO_SUCCESS;
    },
    environ_get: () => ERRNO_SUCCESS,
    args_sizes_get(count: number, size: number) {
      const data = view();
      data.setUint32(count >>> 0, 0, true);
      data.setUint32(size >>> 0, 0, true);
      return ERRNO_SUCCESS;
    },
    args_get: () => ERRNO_SUCCESS,
    proc_exit(code: number): never {
      throw new Error(`${label} wasm called proc_exit(${code})`);
    },
    sched_yield: () => ERRNO_SUCCESS,
    fd_close: () => ERRNO_BADF,
    fd_fdstat_get: () => ERRNO_BADF,
    fd_fdstat_set_flags: () => ERRNO_BADF,
    fd_prestat_get: () => ERRNO_BADF,
    fd_prestat_dir_name: () => ERRNO_BADF,
    fd_read: () => ERRNO_BADF,
    fd_readdir: () => ERRNO_BADF,
    fd_sync: () => ERRNO_BADF,
    fd_seek: () => ERRNO_BADF,
    path_create_directory: () => ERRNO_NOSYS,
    path_filestat_get: () => ERRNO_NOSYS,
    path_open: () => ERRNO_NOSYS,
    path_link: () => ERRNO_NOSYS,
    path_remove_directory: () => ERRNO_NOSYS,
    path_unlink_file: () => ERRNO_NOSYS,
  };

  return {
    imports: { wasi_snapshot_preview1 },
    /** Send the progress events of the next calls to `next`. */
    listen(next: AcOpfProgressListener | undefined) {
      listener = next;
    },
    bind(instance: WebAssembly.Instance) {
      memory = instance.exports.memory as WebAssembly.Memory;
      if (!(memory instanceof WebAssembly.Memory)) {
        throw new Error(`${label} wasm did not export memory`);
      }
      const initialize = instance.exports._initialize;
      if (typeof initialize === "function") initialize();
    },
  };
}
