# ottospace's, for the shells it starts (`terminal_editor`): run once by PROMPT_COMMAND, after your
# profile, it names ottospace's editor as $EDITOR, and leaves $? as your own prompt command expects it.
_ottospace_status=$?
_ottospace_own=${VISUAL:-${EDITOR:-}}
case $_ottospace_own in
  *' edit --wait') ;; # One set by hand stays.
  *)
    [ -n "$_ottospace_own" ] && export OTTOSPACE_USER_EDITOR="$_ottospace_own"
    export EDITOR="$OTTOSPACE_EDITOR" VISUAL="$OTTOSPACE_EDITOR"
    ;;
esac
# Out of your PROMPT_COMMAND again, where it stands first; elsewhere it stays, doing nothing.
PROMPT_COMMAND=${PROMPT_COMMAND#"$OTTOSPACE_HOOK"}
PROMPT_COMMAND=${PROMPT_COMMAND#; }
[ -n "$OTTOSPACE_HOOK_ONLY" ] && export -n PROMPT_COMMAND
unset _ottospace_own OTTOSPACE_EDITOR OTTOSPACE_HOOK OTTOSPACE_HOOK_ONLY OTTOSPACE_PROMPT
(exit $_ottospace_status)
