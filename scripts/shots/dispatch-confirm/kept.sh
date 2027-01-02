#!/bin/sh
# The kept router's stand-in: it reads task 1's brief, then answers with a command, which a plain ask runs at once.
while IFS= read -r line; do
  sleep 0.9
  printf '%s\n' '{"type":"control_request","request_id":"r1","request":{"subtype":"mcp_message","server_name":"ottospace","message":{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"brief","arguments":{"id":1}}}}}'
  IFS= read -r back
  sleep 0.7
  printf '%s\n' '{"type":"result","is_error":false,"result":"{\"do\":\"command\",\"id\":\"split_right\",\"why\":\"Its brief asks for the tests beside it.\"}"}'
done
