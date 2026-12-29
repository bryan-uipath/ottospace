#!/bin/sh
# The dispatcher's stand-in, by the words: a task, an idea, a to-do, a question back, no answer for
# 20 s, else no decision.
in=$(cat)
case "$in" in
  *'<words>speed up the made-up search'*) echo '{"do":"new_task","title":"Speed up the made-up search","text":"speed up the made-up search","repo":"app"}' ;;
  *'<words>the city could'*) echo '{"do":"idea"}' ;;
  *'<words>remind me to water'*) echo '{"do":"todo","text":"water the made-up plants on Friday"}' ;;
  *'<words>the plants'*) echo '{"do":"todo","text":"water the made-up plants before Friday"}' ;;
  *'<words>tell it to hurry'*) echo '{"do":"ask","text":"Which one should hurry?","tasks":[1,2]}' ;;
  *'<words>tidy the'*) sleep 20 ;;
  *) echo '{"do":"none","why":"I heard nothing to do."}' ;;
esac
