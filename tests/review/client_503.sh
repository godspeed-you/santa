#!/bin/sh
# How do real clients behave when the per-address cap refuses parallel
# connections with 503 + Retry-After? (independent rc.2 review)
cdir=$1; port=$2; url=http://127.0.0.1:$port
c=rc2-503-dnf; docker rm -f $c >/dev/null 2>&1
docker run -d --rm --name $c --network host -v "$cdir:/c:ro" fedora:43 sleep 900 >/dev/null
docker exec $c sh -c "rm -f /etc/yum.repos.d/*; printf '[santa]\nname=santa\nbaseurl=$url/rpm/el/stable/\nenabled=1\ngpgcheck=1\nrepo_gpgcheck=1\ngpgkey=file:///c/repo.asc file:///c/pkg.asc\nskip_if_unavailable=False\n' > /etc/yum.repos.d/santa.repo"
echo "== dnf5 (max_parallel_downloads default) against max_connections_per_ip=1"
docker exec $c sh -c 'dnf -y makecache >/tmp/o 2>&1; echo makecache rc=$?; dnf -y install santa-hello >>/tmp/o 2>&1; echo install rc=$?; grep -iE "503|unavailable|error|retry|Complete" /tmp/o | head -6'
docker rm -f $c >/dev/null
c=rc2-503-apt; docker run -d --rm --name $c --network host -v "$cdir:/c:ro" debian:12 sleep 900 >/dev/null
docker exec $c sh -c "rm -f /etc/apt/sources.list /etc/apt/sources.list.d/*; mkdir -p /etc/apt/keyrings; cp /c/repo.asc /etc/apt/keyrings/santa.asc; printf 'Types: deb\nURIs: $url/apt/deb/stable/\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/santa.asc\n' > /etc/apt/sources.list.d/santa.sources"
echo "== apt against max_connections_per_ip=1"
docker exec $c sh -c 'apt-get update >/tmp/o 2>&1; echo update rc=$?; DEBIAN_FRONTEND=noninteractive apt-get install -y santa-hello >>/tmp/o 2>&1; echo install rc=$?; grep -iE "503|unavailable|^E:|^W:" /tmp/o | head -6'
docker rm -f $c >/dev/null
