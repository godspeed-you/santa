#!/bin/sh
# Boots a pinned cloud image as a disposable VM (real kernel, systemd as
# PID 1) and runs a test script in it as root (gate P03 for RPM hosts).
#
#   tests/packages/vm-run.sh <vm-image-name> <files-dir> <script> [args...]
#
# <script> and every file of <files-dir> are served read-only over the
# qemu user-network host alias; the guest verifies their SHA-256 digests
# before running <script> as root via a transient systemd unit. Output is
# returned over the serial console; the VM powers off afterwards. Uses KVM
# when /dev/kvm is usable, otherwise TCG (labeled). No SSH, no ISO tools.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
name=$1; files=$(cd "$2" && pwd); script=$3; shift 3
line=$(awk -v n="$name" '!/^#/ && $1==n' "$here/vm-images.lock")
[ -n "$line" ] || { echo "VM image $name is not pinned in tests/packages/vm-images.lock" >&2; exit 2; }
sum=$(echo "$line" | awk '{print $2}'); url=$(echo "$line" | awk '{print $3}')
cache=${SANTA_VM_CACHE:-$HOME/.cache/santa-vm}; mkdir -p "$cache"
img=$cache/$(basename "$url")
if [ ! -f "$img" ] || [ "$(sha256sum "$img" | cut -c1-64)" != "$sum" ]; then
  curl -fsSL --retry 4 -o "$img.part" "$url"; mv "$img.part" "$img"
fi
[ "$(sha256sum "$img" | cut -c1-64)" = "$sum" ] || { echo "VM image digest mismatch" >&2; exit 1; }
W=$(mktemp -d /tmp/santa-vm.XXXXXX); HP=
trap '[ -z "$HP" ] || kill $HP 2>/dev/null; rm -rf "$W"' EXIT
mkdir "$W/srv"; cp "$files"/* "$W/srv/"; cp "$script" "$W/srv/run-test.sh"
( cd "$W/srv" && sha256sum * > "$W/SUMS" )
args=""; for a in "$@"; do args="$args '$(printf %s "$a" | sed "s/'/'\\\\''/g")'"; done
if [ -w /dev/kvm ]; then accel=kvm; cpu=host; method="KVM"; else accel=tcg; cpu=max; method="TCG (software emulation, slow)"; fi
port=$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
{
  echo "#cloud-config"
  echo "write_files:"
  echo "  - path: /root/vm-run.sh"
  echo "    permissions: '0700'"
  echo "    content: |"
  echo "      #!/bin/sh"
  echo "      # dedicated virtio-serial result channel (the serial console is shared with the kernel and getty)"
  echo "      out=/dev/virtio-ports/santa.out; [ -e \$out ] || out=/dev/ttyS0"
  echo "      exec > \$out 2>&1"
  echo "      echo '@@ guest: test runner started'"
  echo "      systemctl is-system-running --wait >/dev/null 2>&1 || true"
  echo "      mkdir -p /root/t && cd /root/t"
  while read -r s f; do
    echo "      curl -fsS --retry 5 --retry-connrefused -o '$f' 'http://10.0.2.2:$port/$f' || { echo '@@ guest: fetch of $f failed'; echo '@@VM-RUN-EXIT 97'; sync; sleep 2; systemctl poweroff; exit 1; }"
    echo "      [ \"\$(sha256sum '$f' | cut -c1-64)\" = $s ] || { echo '@@VM-RUN-EXIT 98'; sync; sleep 2; systemctl poweroff; exit 1; }"
  done < "$W/SUMS"
  echo "      chmod +x run-test.sh"
  echo "      sh ./run-test.sh $args 2>&1 | sed -u 's/^/@@ /'"
  echo "      echo \"@@VM-RUN-EXIT \$(cat /root/t/.status 2>/dev/null || echo 99)\""
  echo "      sync; sleep 2; systemctl poweroff"
  echo "runcmd:"
  echo "  - [systemd-run, --no-block, --unit=santa-vm-test, --property=StandardOutput=journal, sh, -c, 'sh /root/vm-run.sh']"
} > "$W/srv/user-data"
# Exit status of the test: the wrapper writes it to .status.
sed -i 's#      sh ./run-test.sh \(.*\) 2>&1 | sed -u .s/^/@@ /.#      { sh ./run-test.sh \1 2>\&1; echo $? > /root/t/.status; } | sed -u "s/^/@@ /"#' "$W/srv/user-data"
printf 'instance-id: santa-%s\nlocal-hostname: santa-vm\n' "$$" > "$W/srv/meta-data"
: > "$W/srv/vendor-data"
python3 -I -m http.server --bind 127.0.0.1 --directory "$W/srv" "$port" >/dev/null 2>&1 & HP=$!
qemu-img create -q -f qcow2 -b "$img" -F qcow2 "$W/disk.qcow2" 20G
echo "### VM $name ($(basename "$url"), sha256 $sum), accel $method, $(date -u +%Y-%m-%dT%H:%M:%SZ)"
timeout ${SANTA_VM_TIMEOUT:-3600} qemu-system-x86_64 -machine q35,accel=$accel -cpu $cpu -smp ${SANTA_VM_CPUS:-4} -m 4096 \
  -drive file="$W/disk.qcow2",if=virtio -nic user,model=virtio-net-pci \
  -smbios "type=1,serial=ds=nocloud;s=http://10.0.2.2:$port/" \
  -serial file:"$W/console.log" -display none -no-reboot \
  -device virtio-serial-pci -chardev file,id=santaout,path="$W/out.log" -device virtserialport,chardev=santaout,name=santa.out || true
touch "$W/console.log" "$W/out.log"
cat "$W/out.log" "$W/console.log" > "$W/all.log"
sed -n 's/\r$//; s/^.*@@ //p' "$W/all.log" | grep -v '^@@VM-RUN-EXIT' || true
st=$(sed -n 's/\r$//; s/^.*@@VM-RUN-EXIT \([0-9]*\).*/\1/p' "$W/all.log" | tail -1)
case $st in
  97) echo "VM: the guest could not fetch the test files from the host";;
  98) echo "VM: a test file's digest did not match in the guest";;
  99) echo "VM: the test did not record a status";;
esac
if [ -z "$st" ] || [ "$st" -ge 97 ]; then
  echo "VM run did not complete; cloud-init and runner lines from the console:"
  grep -a -E 'cloud-init|nocloud|NoCloud|santa-vm-test|vm-run|runcmd|10\.0\.2\.2' "$W/console.log" | sed 's/\r$//' | tail -40
  echo "console tail:"; tail -25 "$W/console.log" | sed 's/\r$//'; exit 1
fi
echo "### VM test exit status $st"
exit "$st"
