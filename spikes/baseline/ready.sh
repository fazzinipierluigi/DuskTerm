#!/bin/sh
# Signals readiness for terminals without probe support, then idles.
printf '{"event":"ready","t_ns":0}\n' > "${DT_PROBE_FILE:-${TMPDIR:-/tmp}/dt-probe-unset}"
exec sleep 600
