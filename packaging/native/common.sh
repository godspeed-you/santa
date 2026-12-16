# Santa native package maintainer-script library (SANTA-SPEC-01 §18.5).
# Inlined verbatim into every DEB maintainer script and RPM scriptlet by
# packaging/native/build-packages.sh. POSIX sh; no network, no recursive
# chmod/chown, never follows symbolic links when creating state, never
# changes existing directories or accounts, never starts or enables a
# service, never creates keys, repositories or publications.

SANTA_UNITS="santa-manage.service santa-serve.service"
SANTA_MANAGE=santa-manage
SANTA_SERVE=santa-serve
SANTA_ADMIN=santa-admin

santa_die() { echo "santa: ERROR: $*" >&2; echo "santa: nothing was changed by this step; see /usr/share/doc/santa/OPERATIONS.md section 2" >&2; exit 1; }
santa_warn() { echo "santa: WARNING: $*" >&2; }
santa_note() { echo "santa: $*" >&2; }

# Highest system uid/gid: login.defs SYS_UID_MAX / UID_MIN - 1, default 999.
santa_sys_max() {
  _m=""
  for _f in /etc/login.defs /usr/etc/login.defs; do
    [ -r "$_f" ] || continue
    _m=$(awk '$1=="SYS_UID_MAX"{print $2; exit}' "$_f")
    [ -n "$_m" ] || { _u=$(awk '$1=="UID_MIN"{print $2; exit}' "$_f"); [ -n "$_u" ] && _m=$((_u - 1)); }
    [ -n "$_m" ] && break
  done
  echo "${_m:-999}"
}

santa_uid() { getent passwd "$1" | cut -d: -f3; }
santa_gid_of_user() { getent passwd "$1" | cut -d: -f4; }
santa_gid() { getent group "$1" | cut -d: -f3; }

# An existing account may be reused only if it is an unprivileged system
# account without an interactive shell.
santa_check_user() {
  _e=$(getent passwd "$1") || return 0
  _uid=$(echo "$_e" | cut -d: -f3); _gid=$(echo "$_e" | cut -d: -f4); _sh=$(echo "$_e" | cut -d: -f7)
  _max=$(santa_sys_max)
  [ "$_uid" -ne 0 ] || santa_die "existing account $1 has uid 0"
  [ "$_gid" -ne 0 ] || santa_die "existing account $1 has primary group 0"
  [ "$_uid" -le "$_max" ] || santa_die "existing account $1 (uid $_uid) is not a system account (system uids end at $_max)"
  case $_sh in
    */nologin|*/false) ;;
    *) santa_die "existing account $1 has an interactive shell ($_sh)" ;;
  esac
}

santa_check_group() {
  _e=$(getent group "$1") || return 0
  _gid=$(echo "$_e" | cut -d: -f3)
  [ "$_gid" -ne 0 ] || santa_die "existing group $1 has gid 0"
  [ "$_gid" -le "$(santa_sys_max)" ] || santa_die "existing group $1 (gid $_gid) is not a system group"
}

# Cross-identity boundary: the serving identity is distinct from the
# management identity and cannot reach the management socket group.
santa_check_boundary() {
  santa_check_user "$SANTA_MANAGE"; santa_check_user "$SANTA_SERVE"; santa_check_group "$SANTA_ADMIN"
  _mu=$(santa_uid "$SANTA_MANAGE"); _su=$(santa_uid "$SANTA_SERVE")
  if [ -n "$_mu" ] && [ -n "$_su" ] && [ "$_mu" = "$_su" ]; then
    santa_die "$SANTA_MANAGE and $SANTA_SERVE share uid $_mu"
  fi
  _ag=$(santa_gid "$SANTA_ADMIN")
  if [ -n "$_su" ] && [ -n "$_ag" ]; then
    [ "$(santa_gid_of_user "$SANTA_SERVE")" != "$_ag" ] || santa_die "$SANTA_SERVE has $SANTA_ADMIN as its primary group"
    case ",$(getent group "$SANTA_ADMIN" | cut -d: -f4)," in
      *",$SANTA_SERVE,"*) santa_die "$SANTA_SERVE is a member of $SANTA_ADMIN (management socket group)" ;;
    esac
  fi
  if [ -n "$_su" ] && [ -n "$_mu" ] && [ "$(santa_gid_of_user "$SANTA_SERVE")" = "$(santa_gid_of_user "$SANTA_MANAGE")" ]; then
    santa_die "$SANTA_SERVE and $SANTA_MANAGE share their primary group"
  fi
}

# State paths: <path> <owner> <mode>. Existing paths are validated, never
# modified; symbolic links (custom layouts) need manual adoption.
SANTA_DIRS="/etc/santa:root:755 /etc/santa/trusted:root:755 /etc/santa/keys:santa-manage:700 /var/lib/santa:root:755 /var/lib/santa/private:santa-manage:700 /var/lib/santa/published:santa-manage:755"

santa_check_paths() {
  for _d in $SANTA_DIRS; do
    _p=${_d%%:*}
    if [ -L "$_p" ]; then
      santa_die "$_p is a symbolic link; a custom layout must be adopted manually (OPERATIONS.md section 2b)"
    fi
    if [ -e "$_p" ] && [ ! -d "$_p" ]; then
      santa_die "$_p exists and is not a directory"
    fi
  done
  # Directories in which the package creates entries must be root-owned and
  # not writable by group or others.
  for _p in /etc/santa /var/lib/santa; do
    [ -d "$_p" ] || continue
    [ "$(stat -c %u "$_p")" = 0 ] || santa_die "$_p is not owned by root (owner uid $(stat -c %u "$_p"))"
    case $(stat -c %A "$_p") in
      ?????w????|????????w?) santa_die "$_p is writable by group or others" ;;
    esac
  done
}

santa_preflight() { santa_check_boundary; santa_check_paths; }

santa_nologin() {
  for _s in /usr/sbin/nologin /sbin/nologin /usr/bin/false /bin/false; do
    [ -x "$_s" ] && { echo "$_s"; return; }
  done
  echo /bin/false
}

# Creates missing accounts only; existing ones are validated and reused
# unchanged (santa_check_boundary runs first and again afterwards).
santa_create_accounts() {
  santa_check_boundary
  _nl=$(santa_nologin)
  getent group "$SANTA_ADMIN" >/dev/null || groupadd --system "$SANTA_ADMIN"
  if ! getent passwd "$SANTA_MANAGE" >/dev/null; then
    useradd --system --user-group --no-create-home --home-dir /var/lib/santa --shell "$_nl" \
      --comment "Santa repository management" "$SANTA_MANAGE"
    usermod -a -G "$SANTA_ADMIN" "$SANTA_MANAGE"
  fi
  if ! getent passwd "$SANTA_SERVE" >/dev/null; then
    useradd --system --user-group --no-create-home --home-dir /nonexistent --shell "$_nl" \
      --comment "Santa public distribution" "$SANTA_SERVE"
  fi
  santa_check_boundary
}

# Creates missing state directories (one level each, never through a link);
# existing ones are left exactly as they are, with a warning if they deviate
# from the documented layout.
santa_create_dirs() {
  santa_check_paths
  for _d in $SANTA_DIRS; do
    _p=${_d%%:*}; _r=${_d#*:}; _o=${_r%%:*}; _m=${_r#*:}
    if [ -d "$_p" ]; then
      _ao=$(stat -c %U "$_p"); _am=$(stat -c %a "$_p")
      if [ "$_ao" != "$_o" ] || [ "$_am" != "$_m" ]; then
        santa_warn "$_p is $_ao mode $_am (documented: $_o mode $_m); left unchanged - santa manage validates it at start"
      fi
      continue
    fi
    mkdir -m "$_m" "$_p"
    if [ "$_o" != root ]; then
      chown -h "$_o:" "$_p"
    fi
  done
}

santa_systemd_running() { [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; }

santa_daemon_reload() {
  if santa_systemd_running; then systemctl daemon-reload || santa_warn "systemctl daemon-reload failed"; fi
}

santa_tmpfiles() {
  if santa_systemd_running && command -v systemd-tmpfiles >/dev/null 2>&1; then
    systemd-tmpfiles --create santa.conf || santa_warn "systemd-tmpfiles --create santa.conf failed"
  fi
}

# Hints for an existing standalone (v0.1.0) deployment; nothing is changed.
santa_adoption_hints() {
  for _u in $SANTA_UNITS; do
    if [ -f "/etc/systemd/system/$_u" ] && [ ! -L "/etc/systemd/system/$_u" ]; then
      santa_warn "/etc/systemd/system/$_u overrides the packaged unit (it may run /usr/local/bin/santa); to adopt the packaged unit, compare, remove the local copy, run systemctl daemon-reload and restart (OPERATIONS.md section 2b)"
    fi
  done
  if [ -e /usr/local/bin/santa ]; then
    santa_warn "/usr/local/bin/santa exists and usually precedes /usr/bin/santa in PATH; remove it after adopting the package (OPERATIONS.md section 2b)"
  fi
}

# After an upgrade: services are never restarted by the package.
santa_upgrade_notice() {
  santa_systemd_running || return 0
  for _u in $SANTA_UNITS; do
    if systemctl is-active --quiet "$_u" 2>/dev/null; then
      santa_warn "$_u is running the previous santa binary; restart it explicitly when convenient: systemctl restart $_u"
    fi
  done
}

santa_install_notice() {
  santa_note "installed; no service was enabled or started and no listener was opened."
  santa_note "bootstrap: /usr/share/doc/santa/OPERATIONS.md section 2a (santa init, key generation, systemctl enable --now)"
}

# Package removal: stop and disable the packaged units (their files are
# removed); state, keys, trust material and accounts stay.
santa_stop_disable() {
  santa_systemd_running || return 0
  for _u in $SANTA_UNITS; do
    systemctl stop "$_u" 2>/dev/null || true
    systemctl --no-reload disable "$_u" >/dev/null 2>&1 || true
  done
}

santa_removal_notice() {
  santa_note "preserved: /var/lib/santa (catalog, objects, publications, audit), /etc/santa/keys, /etc/santa/trusted, other files below /etc/santa, and the accounts $SANTA_MANAGE, $SANTA_SERVE and group $SANTA_ADMIN."
  santa_note "destructive cleanup is a separate, explicit operator action (OPERATIONS.md section 2c)."
}
