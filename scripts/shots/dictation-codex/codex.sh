#!/bin/sh
# Stands for `codex app-server`: one job's thread, one command proposed.
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\),"method".*/\1/p')
  case "$line" in
    *'"method":"account/read"'*) printf '{"id":%s,"result":{"account":{"type":"made-up"}}}\n' "$id" ;;
    *'"method":"initialize"'*) printf '{"id":%s,"result":{"codexHome":"/made/up"}}\n' "$id" ;;
    *'"method":"config/read"'*)
      cwd=$(printf '%s' "$line" | sed -n 's/.*"cwd":"\([^"]*\)".*/\1/p')
      printf '{"id":%s,"result":{"config":{"sandbox_mode":"danger-full-access","mcp_servers":{"mail":{"command":"x"}}}}}\n' "$id" ;;
    *'"method":"mcpServerStatus/list"'*) printf '{"id":%s,"result":{"data":[{"name":"mail","runtimeStatus":"disabled","tools":{}}],"nextCursor":null}}\n' "$id" ;;
    *'"method":"thread/start"'*'"default_permissions"'*)
      name=$(printf '%s' "$line" | sed -n 's/.*"default_permissions":"\([^"]*\)".*/\1/p')
      printf '{"id":%s,"result":{"thread":{"id":"t"},"cwd":"%s","runtimeWorkspaceRoots":["%s"],"approvalsReviewer":"user","activePermissionProfile":{"id":"%s"},"sandbox":{"type":"workspaceWrite","writableRoots":[],"networkAccess":false,"excludeTmpdirEnvVar":true,"excludeSlashTmp":true}}}\n' "$id" "$cwd" "$cwd" "$name" ;;
    *'"method":"thread/delete"'* | *'"method":"thread/backgroundTerminals/clean"'*) printf '{"id":%s,"result":{}}\n' "$id" ;;
    *'"method":"turn/start"'*)
      echo '{"method":"item/completed","params":{"threadId":"t","item":{"type":"agentMessage","text":"{\"command\": \"git log --oneline -5\", \"why\": \"The last five commits, one line each.\", \"risk\": \"read\"}"}}}'
      echo '{"method":"turn/completed","params":{"threadId":"t","turn":{"status":"completed"}}}' ;;
  esac
done
