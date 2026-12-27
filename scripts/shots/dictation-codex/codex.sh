#!/bin/sh
# Stands for `codex app-server`: one job's thread, one command proposed.
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\),"method".*/\1/p')
  case "$line" in
    *'"method":"account/read"'*) printf '{"id":%s,"result":{"account":{"type":"made-up"}}}\n' "$id" ;;
    *'"method":"thread/start"'*) printf '{"id":%s,"result":{"thread":{"id":"t"}}}\n' "$id" ;;
    *'"method":"thread/delete"'*) printf '{"id":%s,"result":{}}\n' "$id" ;;
    *'"method":"turn/start"'*)
      echo '{"method":"item/completed","params":{"threadId":"t","item":{"type":"agentMessage","text":"{\"command\": \"git log --oneline -5\", \"why\": \"The last five commits, one line each.\", \"risk\": \"read\"}"}}}'
      echo '{"method":"turn/completed","params":{"threadId":"t","turn":{"status":"completed"}}}' ;;
  esac
done
