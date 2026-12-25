# the Linux case: the engine as an ordinary user, in user namespaces
adduser -D -u 1000 dev 2>/dev/null; echo dev:100000:65536 > /etc/subuid; cp /etc/subuid /etc/subgid; cp /opt/rootlesskit /opt/dockerd-rootless.sh /usr/local/bin/; chmod 755 /usr/local/bin/*
mkdir -p /run/user/1000 /var/lib/docker/rlhome /sys/fs/cgroup/dev; chown dev /run/user/1000 /var/lib/docker/rlhome; chmod 711 /var/lib/docker
mkdir -p /var/lib/docker/ub; for f in newuidmap newgidmap; do cp $(readlink -f /usr/bin/$f) /var/lib/docker/ub/$f; chown root:root /var/lib/docker/ub/$f; chmod 4755 /var/lib/docker/ub/$f; done; mount --make-rshared / ; rm -f /run/user/1000/docker.sock
export H=/var/lib/docker/rlhome
cat > /tmp/start.sh <<'X'
export HOME=/var/lib/docker/rlhome XDG_RUNTIME_DIR=/run/user/1000 PATH=/var/lib/docker/ub:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin DOCKERD_ROOTLESS_ROOTLESSKIT_NET=gvisor-tap-vsock DOCKERD_ROOTLESS_ROOTLESSKIT_PORT_DRIVER=builtin GOMEMLIMIT=96MiB
exec dockerd-rootless.sh --feature containerd-snapshotter=true --firewall-backend=nftables --exec-opt native.cgroupdriver=cgroupfs
X
setsid su dev -s /bin/sh -c 'sh /tmp/start.sh' > /run/rl.log 2>&1 &
i=0; while [ ! -S /run/user/1000/docker.sock ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done; echo "waited $i x 0.1 s"; tail -4 /run/rl.log | cut -c1-260
