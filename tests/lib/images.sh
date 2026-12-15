# Sourced by test and verification scripts (review N-04). The caller sets
# SANTA_IMAGES_LOCK to <repository>/tests/images.lock before sourcing.
#   image_ref <readable-name>  -> immutable reference from the lock file
# Fails for names that are not pinned; never falls back to a tag.
image_ref() {
  _r=$(awk -v n="$1" '!/^#/ && $1==n {print $2}' "${SANTA_IMAGES_LOCK:?SANTA_IMAGES_LOCK not set}" 2>/dev/null)
  if [ -z "$_r" ]; then
    echo "image '$1' is not pinned in tests/images.lock" >&2
    return 1
  fi
  echo "$_r"
}
