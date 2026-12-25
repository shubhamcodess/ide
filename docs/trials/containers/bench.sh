# bench.sh <name> <docker host> ; needs images loaded. MEM = command printing MB
T=${TRIAL_DIR}; cd $T; N=$1; export DOCKER_HOST=$2; P=trial-
ms(){ python3 -I ms.py; }
t(){ local n=$1; shift; local a=$(ms); "$@" >/dev/null 2>>bench-$N.err || echo "FAILED $n"; echo "$n $(( $(ms)-a )) ms"; }
part1(){ python3 -I lat.py trial-base
 docker run -d --name ${P}hog --tmpfs /x:size=3g trial-base sh -c 'dd if=/dev/urandom of=/x/f bs=1M count=2048 2>/dev/null; sleep 600' >/dev/null; echo "memory before $(sh mem-$N.sh)"; sleep 9; echo "2 GB in use $(sh mem-$N.sh)"; docker rm -f ${P}hog >/dev/null; for s in 2 8 20; do sleep $s; echo "after end +${s} $(sh mem-$N.sh)"; done; }
part2(){ B="-v $T/share:/w"; docker run -d --name ${P}f $B trial-base sleep 999 >/dev/null; x(){ docker exec ${P}f sh -c "$1"; }
 t "list 10,000 files" x 'find /w/tree -type f'; t "read them" x 'find /w/tree -type f -print0 | xargs -0 cat'; t "read again" x 'find /w/tree -type f -print0 | xargs -0 cat'; t "copy them" x 'cp -r /w/tree /w/c'; t "delete them" x 'rm -rf /w/c'; docker rm -f ${P}f >/dev/null; }
part3(){ docker volume create ${P}m2 >/dev/null; M="docker run --rm -v ${P}m2:/root/.m2 -v $T/share/spj:/w -w /w trial-maven mvn -q -B"; t "maven, fetching" $M clean package -DskipTests; t "maven build in shared folder" $M -o clean package -DskipTests; t "again" $M -o clean package -DskipTests; rm -rf share/spj/target; }
part4(){ docker volume create ${P}pg >/dev/null; docker run -d --name ${P}pg -e POSTGRES_HOST_AUTH_METHOD=trust -v ${P}pg:/var/lib/postgresql/data trial-postgres >/dev/null; for i in $(seq 1 100); do docker exec ${P}pg pg_isready -h 127.0.0.1 -U postgres >/dev/null 2>&1 && break; sleep 0.2; done
 docker exec ${P}pg pgbench -U postgres -i -s 10 -q postgres 2>&1 | tail -1; docker exec ${P}pg pgbench -U postgres -c 8 -j 4 -T 8 postgres 2>/dev/null | grep -E "^tps"; docker exec ${P}pg pgbench -U postgres -c 8 -j 4 -T 5 -S postgres 2>/dev/null | grep -E "^tps"; echo "with postgres idle $(sh mem-$N.sh)"; docker rm -f ${P}pg >/dev/null; docker volume rm ${P}pg >/dev/null; }
part5(){ docker run -d --name ${P}net -p 127.0.0.1:55991:5000 trial-base sh -c 'while :; do nc -l -p 5000 < /dev/zero; done' >/dev/null; sleep 1; [ $N = ours ] && sh fwd.sh ${P}net 5000 55991; sleep 1; python3 -I net.py tcp 55991; [ $N = ours ] && kill $(cat relay.pid); docker rm -f ${P}net >/dev/null; }
for p in $3; do echo "## $p"; $p; done
