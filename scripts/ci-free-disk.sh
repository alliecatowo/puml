#!/usr/bin/env bash
# Reclaim hosted-runner disk space, but only when it is actually short.
# Removing the preinstalled toolchains takes several minutes.
set -euo pipefail

# Skip the cleanup at or above this much free space (KiB). Default: 64 GiB.
MIN_FREE_KIB="${CI_FREE_DISK_MIN_KIB:-$((64 * 1024 * 1024))}"

available_kib="$(df -k --output=avail / | tail -1 | tr -d '[:space:]')"
if [[ "${available_kib}" =~ ^[0-9]+$ ]] && ((available_kib >= MIN_FREE_KIB)); then
  echo "Skipping disk cleanup: ${available_kib} KiB free (threshold ${MIN_FREE_KIB})."
  exit 0
fi

echo "Disk before reclaim:"
df -h /
# Remove pre-installed software we don't use on Rust+Python CI.
# Reclaims ~25-30 GiB. https://github.com/actions/runner-images/issues/2840
sudo rm -rf \
  /usr/share/dotnet \
  /opt/ghc \
  /opt/hostedtoolcache/CodeQL \
  /usr/local/share/boost \
  /usr/local/lib/android \
  /usr/share/swift \
  ${AGENT_TOOLSDIRECTORY:+"${AGENT_TOOLSDIRECTORY}"} || true
# Clean apt + docker caches.
sudo apt-get clean
docker image prune -af 2>/dev/null || true
echo "Disk after reclaim:"
df -h /
