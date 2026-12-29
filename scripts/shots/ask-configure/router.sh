#!/bin/sh
# The dispatcher's stand-in, by the words: an answer about a setting, a setting to change, a command.
in=$(cat)
case "$in" in
  *'<words>do I have a setting'*) echo '{"do":"reply","task":null,"text":"Yes: hide_dock. It is off now. Say hide the Dock and I will turn it on; it takes effect the next time ottospace starts."}' ;;
  *'<words>hide the dock'*) echo '{"do":"setting","key":"hide_dock","value":true}' ;;
  *'<words>show the dock again'*) echo '{"do":"setting","key":"hide_dock","value":false}' ;;
  *'<words>bring Slag back'*) echo '{"do":"windows","act":"open","apps":["Slack"]}' ;;
  *) echo '{"do":"command","id":"split_right"}' ;;
esac
