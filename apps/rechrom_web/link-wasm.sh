#!/usr/bin/env bash
# rustc exports every unmangled symbol in a cdylib, including internal C
# APIs of optional codecs. Only the JS host and WASI entry points are roots
# of this reactor. Let wasm-ld collect everything unreachable from them.
set -euo pipefail
args=()
while (( $# )); do
  case "$1" in
    --export) shift ;;
    --export=*) ;;
    *) args+=("$1") ;;
  esac
  shift
done
for entry in _initialize wasi_thread_start input start shutdown memory_stats pump frame presented redraw resize focus timer mouse touch wheel key ime resource socket_event navigate send_browser_message; do
  args+=("--export=$entry")
done
args+=(--export-if-defined=scroll_trace_start --export-if-defined=scroll_trace_stop)
args+=(--export-if-defined=memory_usage --export-if-defined=memory_open --export-if-defined=memory_reply --export-if-defined=memory_close)
if [[ -n ${RECHROM_WEB_DEVTOOLS:-} ]]; then
  args+=(--export=install_devtools --export=inspection_request)
fi
if [[ -n ${RECHROM_HOST_SCRIPT:-} ]]; then
  args+=(--export=rechrom_script_dispatch)
fi
# rustc adds the selected toolchain's bin directory to PATH for the linker.
exec rust-lld "${args[@]}"
