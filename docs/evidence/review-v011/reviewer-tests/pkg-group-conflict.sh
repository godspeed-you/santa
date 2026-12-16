#!/bin/sh
# Reviewer reproduction: pre-existing conflicting serve GROUP identity.
# Run inside a disposable container with the package at /pkg/<file>.
set -u
pkg=$1
case $pkg in *.rpm) inst="rpm -i --nodeps"; q="rpm -q santa";; *.deb) inst="dpkg -i"; q="dpkg-query -W -f=\${Status} santa";; esac
groupadd -o -g 0 santa-serve
useradd --system --no-create-home --shell /usr/sbin/nologin -g "$(getent group nogroup >/dev/null && echo nogroup || echo nobody)" santa-serve
echo "pre: $(getent passwd santa-serve) / $(getent group santa-serve)"
$inst "/pkg/$pkg" > /tmp/o 2>&1; rc=$?
tail -n 6 /tmp/o; echo "install exit status: $rc"; echo "package state: $($q 2>&1)"
echo "systemd would run santa-serve.service as Group=santa-serve -> gid $(getent group santa-serve | cut -d: -f3)"
id santa-serve; id santa-manage 2>&1
