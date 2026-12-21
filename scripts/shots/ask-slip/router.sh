#!/bin/sh
# The dispatcher's stand-in, after 1.4 s: "hurry up" as said, to the task looked at (sent at once);
# anything else, its own words to it (held for Send).
in=$(cat)
sleep 1.4
t=$(printf '%s\n' "$in" | sed -n 's/^looking at: task \([0-9]*\).*/\1/p')
case "$in" in
  *'<words>hurry up, the release is at five</words>'*) echo "{\"do\":\"message\",\"task\":$t,\"text\":\"hurry up, the release is at five\"}" ;;
  *) echo "{\"do\":\"message\",\"task\":$t,\"text\":\"Keep the return path in redirect() and add a test for it before the release at five.\"}" ;;
esac
