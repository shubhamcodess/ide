T=${TRIAL_DIR}; cd $T; export DOCKER_HOST=unix://$T/run/docker.sock KFS_KEEP=1 KFS_NOFLUSH=1 VOL=$1; N=$2; bad=0; tot=0; V=trial-cr$1
sh up.sh 4 2048 replace relaxed; sh wait.sh 300 >/dev/null; docker rm -f db >/dev/null 2>&1; docker volume rm $V >/dev/null 2>&1
docker run -d --name db -v $V:/var/lib/postgresql/data -e POSTGRES_HOST_AUTH_METHOD=trust trial-postgres >/dev/null
Q(){ docker exec db psql -h 127.0.0.1 -U postgres "$@"; }
for i in $(seq 1 80); do Q -c 'select 1' >/dev/null 2>&1 && break; sleep 0.2; done; Q -qc 'create table k(i bigint primary key)'
for n in $(seq 1 $N); do
 docker exec db sh -c 'S=$(psql -U postgres -Atqc "select coalesce(max(i),0)+1 from k"); i=$S; while :; do echo "insert into k values($i) returning i;"; i=$((i+1)); done | psql -U postgres -Atq' > ack.txt 2>/dev/null &
 sleep 1.$((RANDOM%9)); kill -9 $(cat run/vm.pid); wait 2>/dev/null; kill $(cat run/gv.pid) 2>/dev/null
 last=$(command grep -E '^[0-9]+$' ack.txt | tail -1); [ -n "$last" ] || echo "round $n had no writes"; sh up.sh 4 2048 replace relaxed; sh wait.sh 300 >/dev/null || { echo "VM did not come back"; exit 1; }
 docker start db >/dev/null || echo "round $n: container did not start"; got=; for i in $(seq 1 80); do got=$(Q -Atqc 'select max(i)||chr(32)||count(*) from k' 2>/dev/null) && break; sleep 0.1; done
 m=${got% *}; c=${got#* }; tot=$((tot+1)); [ -n "$m" ] && [ "$m" -ge "${last:-0}" ] && [ "$m" = "$c" ] || { bad=$((bad+1)); echo "round $n: confirmed $last, found $got"; }
done; echo "volumes $1: $tot kills, $bad losses, last $got"; docker exec db pg_amcheck -U postgres --all && echo "database check ok"; docker rm -f db >/dev/null; docker volume rm $V >/dev/null; docker images -q | wc -l; sh sh.sh 'dmesg | grep -iE "ext4.*(error|corrupt)" | tail -3'; sh down.sh
