#!/bin/sh
# The kept router's stand-in: it answers from what the search found for it, else as a router that has nothing
# (an older build's) does: a question is new work.
say() { sleep 1.2; printf '{"type":"result","is_error":false,"result":"%s"}\n' "$1"; }
while IFS= read -r line; do
  case "$line" in
    *"<words>what time"*02:30*) say '{\"do\":\"reply\",\"task\":null,\"text\":\"At 02:30 each night. It keeps 14 days.\",\"why\":\"Its handoff says so.\"}' ;;
    *"<words>what time"*) say '{\"do\":\"new_task\",\"title\":\"What time does the database backup run\",\"text\":\"what time does the database backup run\",\"why\":\"It is a question the lists do not answer.\"}' ;;
    *"<words>why did"*) say '{\"do\":\"new_task\",\"title\":\"Why did the build machine restart\",\"text\":\"why did the build machine restart\",\"why\":\"It is a question the lists do not answer.\"}' ;;
    *) say '{\"do\":\"message\",\"task\":2,\"text\":\"Use the v2 key format in the token cache.\",\"why\":\"It is about the token cache.\"}' ;;
  esac
done
