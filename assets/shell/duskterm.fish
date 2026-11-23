# DuskTerm shell integration for fish. Loaded through XDG_DATA_DIRS, it never edits user files.
if status is-interactive; and not set -q __DUSKTERM_LOADED
    set -g __DUSKTERM_LOADED 1
    set -g __dt_started 0

    function __dt_prompt --on-event fish_prompt
        printf '\e]7;file://%s%s\a' (prompt_hostname) (string escape --style=url -- $PWD | string replace -a '%2F' '/')
        printf '\e]133;A\a'
    end

    function __dt_preexec --on-event fish_preexec
        set -g __dt_started 1
        printf '\e]133;C\a'
    end

    function __dt_postexec --on-event fish_postexec
        set -l exit_status $status
        printf '\e]133;D;%s\a' $exit_status
    end

    function __dt_wrap_prompt --on-event fish_prompt
        functions -e __dt_wrap_prompt
        functions -c fish_prompt __dt_original_prompt
        function fish_prompt
            __dt_original_prompt
            printf '\e]133;B\a'
        end
    end
end
