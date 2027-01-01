#!/usr/bin/env bash
# rustc wrapper: force the classic ld64 linker (macOS 26+ default linker
# emits dylibs with a mis-aligned LINKEDIT string pool that dyld rejects).
#
# Used via RUSTC_WRAPPER because Cargo skips RUSTFLAGS for host units
# (proc-macros, build scripts) in cross builds — exactly the units whose
# dylibs must be valid to dlopen. The wrapper receives the rustc path as
# $1; version/print probes must not get the extra flag.
for a in "$@"; do
  case "$a" in
    --version | -V | -vV | --print | --verbose) exec "$@" ;;
  esac
done
# Guard: never let a rustc invocation outside this wrapper produce a
# corrupt dylib (Cargo forgets to recompile deleted dylibs on the next
# `tauri build` step if their fingerprints are considered fresh).
if [[ "${FOX_REQUIRE_CLASSIC_LINKER:-0}" == "1" ]]; then
  for a in "$@"; do
    if [[ "$a" == "-C" || "$a" == "-C link-arg=-ld_classic" ]]; then :; fi
  done
  case " $* " in
    *"-C link-arg=-ld_classic"*) ;;
    *) echo "FOX_REQUIRE_CLASSIC_LINKER: rustc invoked without -ld_classic" >&2; exit 1 ;;
  esac
fi
exec "$@" -C link-arg=-ld_classic
