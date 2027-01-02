#!/bin/sh
# `codex app-server`'s stand-in for Ask: each ask lists the tasks, reads task 1's brief, then answers with
# its own words to task 1 (held for Send). `$0.out` beside it: signed out.
look() {
  printf '{"id":%s,"method":"item/tool/call","params":{"threadId":"t","tool":"%s","arguments":%s}}\n' "$1" "$2" "$3"
  IFS= read -r back
}
[ -e "$0.out" ] && account=null || account='{"type":"made-up"}'
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\),"method".*/\1/p')
  case "$line" in
    *'"method":"account/read"'*) printf '{"id":%s,"result":{"account":%s,"requiresOpenaiAuth":true}}\n' "$id" "$account" ;;
    *'"method":"thread/start"'*)
      printf '{"id":%s,"result":{"isolatedDynamicTools":true,"thread":{"id":"t","environments":[]}}}\n' "$id" ;;
    *'"method":"turn/start"'*)
      sleep 0.9
      look 90 tasks '{}'
      sleep 0.6
      look 91 brief '{"id":1}'
      sleep 0.7
      printf '%s\n' '{"method":"item/completed","params":{"threadId":"t","item":{"type":"agentMessage","text":"{\"do\":\"message\",\"task\":1,\"text\":\"Move the return path to 3.1 of the made-up crate, then run the redirect test.\",\"why\":\"Its brief is the one about the return path.\"}"}}}'
      printf '%s\n' '{"method":"turn/completed","params":{"threadId":"t","turn":{"status":"completed"}}}' ;;
  esac
done
