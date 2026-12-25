#!/bin/sh
export PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME=/root
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t devtmpfs dev /dev 2>/dev/null
mkdir -p /dev/pts /dev/shm; mount -t devpts devpts /dev/pts; mount -t tmpfs tmpfs /dev/shm; mount -t tmpfs tmpfs /run; mount -t tmpfs tmpfs /tmp
mount -t cgroup2 cgroup2 /sys/fs/cgroup
ip link set lo up; ip addr add 192.168.127.2/24 dev eth0; ip link set eth0 up; ip route add default via 192.168.127.1
hostname box; echo 1 > /proc/sys/net/ipv4/ip_forward
echo "up $(cut -d' ' -f1 /proc/uptime)"
if [ ! -x /usr/bin/socat ]; then apk add --no-cache iptables e2fsprogs socat zram-init fio 2>&1 | tail -3; fi
socat -t 90 VSOCK-LISTEN:1024,reuseaddr,fork EXEC:/bin/sh,stderr &
if ! blkid /dev/vda | grep -q ext4; then mkfs.ext4 -q -E lazy_itable_init=1,lazy_journal_init=1 /dev/vda; fi
mount -o discard,noatime /dev/vda /var/lib/docker || { echo "no data disk"; }
if [ -b /dev/vdb ]; then blkid /dev/vdb | grep -q ext4 || mkfs.ext4 -q -E lazy_itable_init=1,lazy_journal_init=1 /dev/vdb; mkdir -p /var/lib/docker/volumes; mount -o discard,noatime /dev/vdb /var/lib/docker/volumes; fi
grep -q slowrcu /proc/cmdline || echo 1 > /sys/kernel/rcu_expedited
echo 200 > /sys/module/page_reporting/parameters/page_reporting_delay_ms
mount -t virtiofs share /share 2>/dev/null; mkdir -p ${TRIAL_DIR}/share; mount --bind /share ${TRIAL_DIR}/share
mkdir -p /sys/fs/cgroup/init; for p in $(cat /sys/fs/cgroup/cgroup.procs); do echo $p > /sys/fs/cgroup/init/cgroup.procs 2>/dev/null; done
sed 's/ / +/g; s/^/+/' /sys/fs/cgroup/cgroup.controllers > /sys/fs/cgroup/cgroup.subtree_control 2>/dev/null
socat -t 86400 VSOCK-LISTEN:1025,reuseaddr,fork UNIX-CONNECT:/run/docker.sock &
GOMEMLIMIT=96MiB dockerd > /run/dockerd.log 2>&1 &
while :; do wait; sleep 1; done
