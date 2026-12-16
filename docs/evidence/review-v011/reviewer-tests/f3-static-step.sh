# Explicit conditions: a negated pipeline ("! cmd") never fails a
# bash -e step (the v0.1.0 form of this check could not fail).
for f in dist/santa-*-linux-musl; do
  file "$f"
  if readelf -l "$f" | grep -q INTERP; then echo "$f has a program interpreter (dynamic)"; exit 1; fi
  if readelf -d "$f" | grep -q NEEDED; then echo "$f needs shared libraries"; exit 1; fi
done
