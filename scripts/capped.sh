#!/usr/bin/env bash
# Puts work into the systemd user slice `cipo.slice`, which holds every limit:
#
#   capped.sh --join <pid>          move a running process (devenv's enterShell: the shell itself)
#   capped.sh <tool> [arguments…]   run a tool in it, for use outside a devenv shell
#
# The limits are on the slice, not on each process, and everything in it shares them: separate
# caps do not add up — the `devenv up` app, a `cargo test` and rust-analyzer could each stay
# under their own and still fill the machine together. Children inherit their parent's cgroup, so
# a shell joined once takes everything started from it along: Claude Code, rust-analyzer, cargo,
# `devenv up`.
#
# - Memory: a hard cap at 50% of RAM, and up to as much again in swap (a percentage here is of
#   RAM, not of swap), so a build past the cap pages out its own idle memory rather than being killed, and never pushes the desktop's into swap or takes all of it.
#   Past both, the kernel OOM-kills the largest process inside. No MemoryHigh: past it the kernel
#   throttles and reclaims, which is a slowdown rather than a limit.
# - CPU: `CPUWeight=idle`, no quota and no pinning. The slice gets every core while nothing else
#   wants them and yields at once to anything outside it (the desktop), so a build never freezes
#   the machine and is never slowed down for nothing. How many jobs it runs is `.cargo/config.toml`'s.
#
# `CIPO_NO_CAP=1` skips all of it, and so does the lack of a user systemd bus.
set -euo pipefail

SLICE=cipo.slice
SLICE_LIMITS=(
  MemoryHigh=infinity
  MemoryMax=50%
  MemorySwapMax=50%
  CPUQuota=
  CPUWeight=idle
)

limit_slice() {
  systemctl --user set-property --runtime "$SLICE" "${SLICE_LIMITS[@]}" 2>/dev/null
}

in_slice() {
  grep -qs "/$SLICE/" "/proc/${1:-self}/cgroup"
}

if [ "${1:-}" = --join ]; then
  pid=${2:?usage: capped.sh --join <pid>}
  [ -z "${CIPO_NO_CAP:-}" ] || exit 0
  in_slice "$pid" && exit 0
  # A scope is the one unit that adopts running processes; systemd-run can only start new ones,
  # so ask the manager directly. The scope is collected when the process exits.
  busctl --user --quiet call org.freedesktop.systemd1 /org/freedesktop/systemd1 \
    org.freedesktop.systemd1.Manager StartTransientUnit 'ssa(sv)a(sa(sv))' \
    "cipo-shell-$pid.scope" fail 3 \
    PIDs au 1 "$pid" \
    Slice s "$SLICE" \
    CollectMode s inactive-or-failed \
    0
  limit_slice
  exit
fi

tool=${1:?usage: capped.sh <tool> [arguments…] | --join <pid>}
shift
real=$(command -v -- "$tool") || {
  echo "capped.sh: no $tool on PATH" >&2
  exit 127
}

# Already inside the slice (a joined shell, or a cargo that rust-analyzer started): it is under
# the limits already, so stay put rather than nesting.
if [ -n "${CIPO_NO_CAP:-}" ] || in_slice || ! limit_slice; then
  exec "$real" "$@"
fi

exec systemd-run --user --scope --quiet --collect --slice="$SLICE" \
  --unit="cipo-$tool-$$" -- "$real" "$@"
