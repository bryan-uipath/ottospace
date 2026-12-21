#!/bin/sh
# The dispatcher's stand-in: a reply first, then a task in its own words (a proposal).
cat >/dev/null
count="$(dirname "$0")/count"
n=$(cat "$count" 2>/dev/null || echo 0)
echo $((n + 1)) >"$count"
case $n in
  0) echo '{"do":"reply","task":null,"text":"Nothing waits on you: both tasks are running."}' ;;
  *) echo '{"do":"new_task","title":"Repair sign-in","text":"Repair the sign-in flow: the login page loops after a password reset."}' ;;
esac
