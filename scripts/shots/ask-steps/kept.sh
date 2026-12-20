#!/bin/sh
# The kept router's stand-in (`say_warm`): each turn answered after 3 s, as a cold start would.
while IFS= read -r line; do
  sleep 3
  printf '{"type":"result","is_error":false,"result":"{\\"do\\":\\"reply\\",\\"task\\":null,\\"text\\":\\"Nothing waits on you: both tasks are running.\\"}"}\n'
done
