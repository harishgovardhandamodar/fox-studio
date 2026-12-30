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
exec "$@" -C link-arg=-ld_classic
