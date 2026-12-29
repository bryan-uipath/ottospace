#!/bin/sh
# The kept router's stand-in: the tasks, then task 1's brief, then its answer once `go` is there.
ask() {
  printf '{"type":"control_request","request_id":"%s","request":{"subtype":"mcp_message","server_name":"ottospace","message":{"jsonrpc":"2.0","id":1,"method":"tools/call","params":%s}}}\n' "$1" "$2"
  IFS= read -r back
}
go=$(dirname "$0")/go
while IFS= read -r line; do
  sleep 0.6
  ask r1 '{"name":"tasks","arguments":{}}'
  sleep 0.6
  ask r2 '{"name":"brief","arguments":{"id":1}}'
  n=0; while [ ! -e "$go" ] && [ $n -lt 200 ]; do sleep 0.1; n=$((n + 1)); done
  printf '%s\n' '{"type":"result","is_error":false,"result":"{\"do\":\"reply\",\"task\":1,\"text\":\"A test for a user with no session, then its tests run.\",\"why\":\"Its handoff says so.\"}"}'
done
