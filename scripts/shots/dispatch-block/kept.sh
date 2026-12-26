#!/bin/sh
# The kept router's stand-in, its look-ups asked as the CLI asks them (`mcp_message`): the tasks, then
# task 1's brief, then its answer, its own words to task 1 (held for Send).
ask() {
  printf '{"type":"control_request","request_id":"%s","request":{"subtype":"mcp_message","server_name":"ottospace","message":{"jsonrpc":"2.0","id":1,"method":"tools/call","params":%s}}}\n' "$1" "$2"
  IFS= read -r -t 2 back # a build with no look-ups never answers
}
while IFS= read -r line; do
  sleep 0.9
  ask r1 '{"name":"tasks","arguments":{}}'
  sleep 0.6
  ask r2 '{"name":"brief","arguments":{"id":1}}'
  sleep 0.7
  printf '%s\n' '{"type":"result","is_error":false,"result":"{\"do\":\"message\",\"task\":1,\"text\":\"Move the return path to 3.1 of the made-up crate, then run the redirect test.\",\"why\":\"Its brief is the one about the return path.\"}"}'
done
