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

# Messages are kept below 72 columns per line: some package managers
# (dnf5) truncate longer scriptlet output lines.
# santa_die: a check before any change failed; santa_fail: a step failed
# after earlier steps of this script changed something (NF-2).
santa_doc() { echo "santa: ERROR: see OPERATIONS.md section 2 (/usr/share/doc/santa" >&2; echo "santa: ERROR: or docs/ in https://github.com/godspeed-you/santa)" >&2; }
santa_die() { for _l in "$@"; do echo "santa: ERROR: $_l" >&2; done; echo "santa: ERROR: nothing was changed by this step;" >&2; santa_doc; exit 1; }
santa_fail() { for _l in "$@"; do echo "santa: ERROR: $_l" >&2; done; echo "santa: ERROR: accounts created before this point remain;" >&2; echo "santa: ERROR: fix the cause, then complete the installation" >&2; santa_doc; exit 1; }
santa_warn() { for _l in "$@"; do echo "santa: WARNING: $_l" >&2; done; }
santa_note() { for _l in "$@"; do echo "santa: $_l" >&2; done; }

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
# Groups that list $1 as a member (supplementary groups, by name).
santa_member_of() { getent group | awk -F: -v u="$1" '{n = split($4, m, ","); for (i = 1; i <= n; i++) if (m[i] == u) print $1}'; }
# Number of accounts / groups with uid / gid $1.
santa_uid_count() { getent passwd | awk -F: -v i="$1" '$3 == i' | wc -l; }
santa_gid_count() { getent group | awk -F: -v i="$1" '$3 == i' | wc -l; }

# A group may be reused only if it is a unique, unprivileged system group.
santa_check_group() {
  _e=$(getent group "$1") || return 0
  _gid=$(echo "$_e" | cut -d: -f3)
  [ "$_gid" -ne 0 ] || santa_die "group $1 has gid 0"
  [ "$_gid" -le "$(santa_sys_max)" ] || santa_die "group $1 (gid $_gid) is not a system group"
  [ "$(santa_gid_count "$_gid")" -eq 1 ] || santa_die "group $1 shares gid $_gid with another group"
}

# An existing account may be reused only if it is a unique, unprivileged
# system account without an interactive shell whose primary group is the
# group of the same name (review NF-1: systemd runs the units with exactly
# these identities).
santa_check_user() {
  _e=$(getent passwd "$1") || return 0
  _uid=$(echo "$_e" | cut -d: -f3); _gid=$(echo "$_e" | cut -d: -f4); _sh=$(echo "$_e" | cut -d: -f7)
  _max=$(santa_sys_max)
  [ "$_uid" -ne 0 ] || santa_die "$1 has uid 0"
  [ "$_gid" -ne 0 ] || santa_die "$1 has primary group 0"
  [ "$_uid" -le "$_max" ] || santa_die "$1 (uid $_uid) is not a system account" "(system uids end at $_max)"
  [ "$(santa_uid_count "$_uid")" -eq 1 ] || santa_die "$1 shares uid $_uid with another account"
  case $_sh in
    */nologin|*/false) ;;
    *) santa_die "$1 has an interactive shell: $_sh" ;;
  esac
  _pg=$(santa_gid "$1")
  [ -n "$_pg" ] && [ "$_pg" = "$_gid" ] || santa_die "the primary group of $1 is not the group $1"
}

# Cross-identity boundary, for existing accounts, groups and memberships
# (also leftovers of an earlier failed installation), checked before any
# change: identities are distinct; the serving identity has no
# supplementary group and cannot reach the management socket group; the
# management identity has no supplementary group other than santa-admin.
santa_check_boundary() {
  for _g in "$SANTA_ADMIN" "$SANTA_MANAGE" "$SANTA_SERVE"; do santa_check_group "$_g"; done
  santa_check_user "$SANTA_MANAGE"; santa_check_user "$SANTA_SERVE"
  _mu=$(santa_uid "$SANTA_MANAGE"); _su=$(santa_uid "$SANTA_SERVE")
  if [ -n "$_mu" ] && [ -n "$_su" ] && [ "$_mu" = "$_su" ]; then
    santa_die "$SANTA_MANAGE and $SANTA_SERVE share uid $_mu"
  fi
  _ag=$(santa_gid "$SANTA_ADMIN"); _mg=$(santa_gid "$SANTA_MANAGE"); _sg=$(santa_gid "$SANTA_SERVE")
  for _p in "$_ag:$_mg" "$_ag:$_sg" "$_mg:$_sg"; do
    case $_p in :*|*:) continue ;; esac
    [ "${_p%%:*}" != "${_p#*:}" ] || santa_die "the groups $SANTA_ADMIN, $SANTA_MANAGE and" "$SANTA_SERVE must have distinct gids"
  done
  _x=$(santa_member_of "$SANTA_SERVE" | tr '\n' ' ')
  [ -z "$_x" ] || santa_die "$SANTA_SERVE is a member of: $_x" "(the serving identity has no supplementary groups)"
  _x=$(santa_member_of "$SANTA_MANAGE" | grep -vx "$SANTA_ADMIN" | tr '\n' ' ')
  [ -z "$_x" ] || santa_die "$SANTA_MANAGE is a member of: $_x" "(allowed: $SANTA_ADMIN only)"
  # A group of a missing account is reused only if it has no members.
  for _g in "$SANTA_MANAGE" "$SANTA_SERVE"; do
    if ! getent passwd "$_g" >/dev/null && getent group "$_g" >/dev/null; then
      [ -z "$(getent group "$_g" | cut -d: -f4)" ] || santa_die "group $_g has members but no account $_g"
    fi
  done
}

# State paths: <path> <owner> <mode>. Existing paths are validated, never
# modified; symbolic links (custom layouts) need manual adoption.
SANTA_DIRS="/etc/santa:root:755 /etc/santa/trusted:root:755 /etc/santa/keys:santa-manage:700 /var/lib/santa:root:755 /var/lib/santa/private:santa-manage:700 /var/lib/santa/published:santa-manage:755"

santa_check_paths() {
  for _d in $SANTA_DIRS; do
    _p=${_d%%:*}
    if [ -L "$_p" ]; then
      santa_die "$_p is a symbolic link;" "custom layouts are adopted manually (OPERATIONS.md 2b)"
    fi
    if [ -e "$_p" ] && [ ! -d "$_p" ]; then
      santa_die "$_p exists and is not a directory"
    fi
  done
  # Directories in which the package creates entries must be root-owned and
  # not writable by group or others.
  for _p in /etc/santa /var/lib/santa; do
    [ -d "$_p" ] || continue
    [ "$(stat -c %u "$_p")" = 0 ] || santa_die "$_p is not owned by root (uid $(stat -c %u "$_p"))"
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
# unchanged. Every precondition is checked first (santa_check_boundary), so
# a refusal changes nothing; a failure of useradd/groupadd/usermod itself
# can leave the groups or accounts created before it (NF-2, documented in
# OPERATIONS.md section 2.0).
santa_create_accounts() {
  santa_check_boundary
  _nl=$(santa_nologin)
  getent group "$SANTA_ADMIN" >/dev/null || groupadd --system "$SANTA_ADMIN"
  for _u in "$SANTA_MANAGE" "$SANTA_SERVE"; do
    getent passwd "$_u" >/dev/null && continue
    case $_u in
      "$SANTA_MANAGE") _h=/var/lib/santa; _c="Santa repository management" ;;
      *) _h=/nonexistent; _c="Santa public distribution" ;;
    esac
    # A leftover group of the same name (validated above) is reused.
    getent group "$_u" >/dev/null || groupadd --system "$_u"
    useradd --system --gid "$_u" --no-create-home --home-dir "$_h" --shell "$_nl" --comment "$_c" "$_u"
    [ "$_u" != "$SANTA_MANAGE" ] || usermod -a -G "$SANTA_ADMIN" "$SANTA_MANAGE"
  done
  ( santa_die() { santa_fail "$@"; }; santa_check_boundary )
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
        santa_warn "$_p is $_ao mode $_am" "  (documented: $_o mode $_m); left unchanged," "  santa manage validates the layout at start"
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
      santa_warn "/etc/systemd/system/$_u" "  overrides the packaged unit (and may run" "  /usr/local/bin/santa); adopt it: OPERATIONS.md 2b"
    fi
  done
  if [ -e /usr/local/bin/santa ]; then
    santa_warn "/usr/local/bin/santa exists and precedes" "  /usr/bin/santa in PATH; remove it when adopting" "  the package (OPERATIONS.md 2b)"
  fi
}

# After an upgrade: services are never restarted by the package.
santa_upgrade_notice() {
  santa_systemd_running || return 0
  for _u in $SANTA_UNITS; do
    if systemctl is-active --quiet "$_u" 2>/dev/null; then
      santa_warn "$_u runs the previous binary;" "  restart it when convenient: systemctl restart $_u"
    fi
  done
}

santa_install_notice() {
  santa_note "installed; no service was enabled or started" "and no listener was opened. Bootstrap:" "/usr/share/doc/santa/OPERATIONS.md section 2a"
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
  santa_note "preserved: /var/lib/santa (catalog, objects," "publications, audit), /etc/santa/keys, /etc/santa/trusted," "other files in /etc/santa, the accounts $SANTA_MANAGE," "$SANTA_SERVE and the group $SANTA_ADMIN. Destructive" "cleanup is a separate operator action (OPERATIONS.md 2c)."
}
