# deep.sh <share of free memory to sweep, percent>
for i in 1 2 3; do echo 2G > /sys/fs/cgroup/memory.reclaim; done 2>/dev/null; echo 2 > /proc/sys/vm/drop_caches
for i in 1 2 3 4 5 6; do echo 1 > /proc/sys/vm/compact_memory; done
if [ "$1" -gt 0 ]; then n=$(awk -v p=$1 '/MemFree/{print int($2/1024*p/100)}' /proc/meminfo); mkdir -p /tmp/h; mount -t tmpfs -o size=${n}m t /tmp/h; dd if=/dev/zero of=/tmp/h/f bs=1M 2>/dev/null; umount /tmp/h; for i in 1 2 3 4 5 6; do echo 1 > /proc/sys/vm/compact_memory; done; fi
