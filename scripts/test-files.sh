#!/bin/bash
# Smoke test of the /agents/{id}/files endpoints against a running service.
#   AGENTPC_URL=http://127.0.0.1:8797 AGENTPC_TOKEN=... scripts/test-files.sh
set -u
A=${AGENTPC_URL:-http://127.0.0.1:8797}; H="Authorization: Bearer ${AGENTPC_TOKEN:?set AGENTPC_TOKEN}"; ID=${ID:-ftest}
fail=0; ok() { echo "ok   $1"; }; bad() { echo "FAIL $1"; fail=1; }
code() { curl -s -o /dev/null -w "%{http_code}" -H "$H" "$@"; }
curl -s -o /dev/null -H "$H" -H 'content-type: application/json' -XPOST $A/agents -d "{\"id\":\"$ID\"}"
F="$A/agents/$ID/files"
[ "$(code -XPUT "$F?path=work/notes/a.txt" --data-binary $'hello\nмир\n')" = 200 ] && ok put || bad put
[ "$(code -XPUT "$F?path=work/notes/a.txt&append=true" --data-binary 'more')" = 200 ] && ok append || bad append
[ "$(curl -s -H "$H" "$F?path=work/notes/a.txt")" = $'hello\nмир\nmore' ] && ok "get content" || bad "get content"
curl -s -H "$H" "$F?path=work" | grep -q '"name":"notes"' && ok "list dir" || bad "list dir"
curl -s -H "$H" "$F?path=~" | grep -q '"name":"work"' && ok "list ~" || bad "list ~"
[ "$(code "$F?path=/etc/shadow")" = 403 ] && ok "shadow forbidden" || bad "shadow forbidden"
[ "$(code "$F?path=nope.txt")" = 404 ] && ok "missing 404" || bad "missing 404"
head -c 5000000 /dev/urandom > /tmp/blob.$$; code -XPUT "$F?path=blob.bin" --data-binary @/tmp/blob.$$ >/dev/null
curl -s -H "$H" "$F?path=blob.bin" | cmp -s - /tmp/blob.$$ && ok "5 MB binary roundtrip" || bad "5 MB binary roundtrip"; rm -f /tmp/blob.$$
[ "$(code -XPUT "$F?path=/etc/evil" --data-binary x)" = 403 ] && ok "write /etc forbidden" || bad "write /etc forbidden"
[ "$(code -XDELETE "$F?path=~&recursive=true")" = 400 ] && ok "home delete refused" || bad "home delete refused"
[ "$(code -XDELETE "$F?path=work&recursive=true")" = 200 ] && [ "$(code "$F?path=work")" = 404 ] && ok "recursive delete" || bad "recursive delete"
[ "$(curl -s -o /dev/null -w '%{http_code}' "$F?path=x")" = 401 ] && ok "no token 401" || bad "no token 401"
curl -s -o /dev/null -H "$H" -H 'content-type: application/json' -XPOST $A/agents/$ID/control -d '{"holder":"user"}'
[ "$(code "$F?path=x")" = 423 ] && ok "paused 423" || bad "paused 423"
curl -s -o /dev/null -H "$H" -H 'content-type: application/json' -XPOST $A/agents/$ID/control -d '{"holder":"agent"}'
curl -s -o /dev/null -H "$H" -XDELETE "$A/agents/$ID?purge=true"
exit $fail
