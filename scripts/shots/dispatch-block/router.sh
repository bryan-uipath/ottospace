#!/bin/sh
# The dispatcher's stand-in, after 1.4 s: your words filed or passed on as said; "tell it …" and
# "ask it …", its own words to the task looked at (held for Send); "snooze …", an hour (held).
in=$(cat)
sleep 1.4
t=$(printf '%s\n' "$in" | sed -n 's/^looking at: task \([0-9]*\).*/\1/p')
w=$(printf '%s\n' "$in" | sed -n 's/.*<words>\(.*\)<\/words>.*/\1/p')
case "$w" in
  fix*) echo "{\"do\":\"new_task\",\"title\":\"Fix the made-up login redirect\",\"text\":\"$w\",\"repo\":\"app\",\"why\":\"It is new work: no open task is about the redirect.\"}" ;;
  "tell it"*) echo "{\"do\":\"message\",\"task\":$t,\"text\":\"Keep the return path in redirect() and add a test for it before the release at five.\",\"why\":\"You said it for the task you are looking at.\"}" ;;
  "ask it"*) echo "{\"do\":\"message\",\"task\":$t,\"text\":\"Stop, and undo the change to redirect().\",\"why\":\"You want its change taken back.\"}" ;;
  snooze*) echo "{\"do\":\"snooze\",\"task\":$t,\"minutes\":60,\"why\":\"You named an hour.\"}" ;;
  *) echo "{\"do\":\"message\",\"task\":$t,\"text\":\"$w\",\"why\":\"It is about the task you are looking at.\"}" ;;
esac
