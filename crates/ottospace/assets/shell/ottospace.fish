# ottospace's, for the shells it starts (`terminal_editor`): puts your XDG_DATA_DIRS back, and at the
# first prompt, after your config.fish, names ottospace's editor as $EDITOR.
if set -q OTTOSPACE_XDG_DATA_DIRS
    set -gx XDG_DATA_DIRS $OTTOSPACE_XDG_DATA_DIRS
    set -e OTTOSPACE_XDG_DATA_DIRS
else
    set -e XDG_DATA_DIRS
end

if status is-interactive
    function _ottospace_editor --on-event fish_prompt
        functions -e _ottospace_editor
        set -l own "$VISUAL"
        test -n "$own"; or set own "$EDITOR"
        # One set by hand stays.
        if test -n "$OTTOSPACE_EDITOR"; and not string match -q -- '* edit --wait' "$own"
            test -n "$own"; and set -gx OTTOSPACE_USER_EDITOR "$own"
            set -gx EDITOR "$OTTOSPACE_EDITOR"
            set -gx VISUAL "$OTTOSPACE_EDITOR"
        end
        set -e OTTOSPACE_EDITOR
    end
end
