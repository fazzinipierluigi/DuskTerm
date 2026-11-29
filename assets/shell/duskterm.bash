# DuskTerm shell integration for bash. Loaded through --rcfile, it never edits user files.
if [[ -f /etc/bash.bashrc ]]; then source /etc/bash.bashrc; fi
if [[ -r "$HOME/.bashrc" ]]; then source "$HOME/.bashrc"; fi

if [[ $- == *i* && -z "${__DUSKTERM_LOADED:-}" ]]; then
    __DUSKTERM_LOADED=1
    __dt_started=0
    __dt_waiting=0

    __dt_encode_path() {
        local LC_ALL=C text=$1 out= char index
        for ((index = 0; index < ${#text}; index++)); do
            char=${text:index:1}
            case $char in
                [a-zA-Z0-9/._~-]) out+=$char ;;
                *) printf -v char '%%%02X' "'$char"; out+=$char ;;
            esac
        done
        printf '%s' "$out"
    }

    __dt_before_prompt() {
        local status=$?
        __dt_waiting=0
        if ((__dt_started)); then printf '\e]133;D;%s\a' "$status"; fi
        __dt_started=1
        printf '\e]7;file://%s%s\a' "${HOSTNAME:-localhost}" "$(__dt_encode_path "$PWD")"
        printf '\e]133;A\a'
        return "$status"
    }

    __dt_after_prompt() {
        local status=$?
        local mark='\[\e]133;B\a\]'
        PS1=${PS1%"$mark"}$mark
        __dt_waiting=1
        return "$status"
    }

    if [[ "$(declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
        PROMPT_COMMAND=(__dt_before_prompt "${PROMPT_COMMAND[@]}" __dt_after_prompt)
    else
        __dt_user_command=${PROMPT_COMMAND:-}
        while [[ $__dt_user_command == *[[:space:]\;] ]]; do __dt_user_command=${__dt_user_command%?}; done
        PROMPT_COMMAND="__dt_before_prompt${__dt_user_command:+; $__dt_user_command}; __dt_after_prompt"
        unset __dt_user_command
    fi
    if ((BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4))); then
        PS0=${PS0:-}$'\e]133;C\a'
    elif [[ -z "$(trap -p DEBUG)" ]]; then
        # Bash before 4.4 (the macOS system bash is 3.2) has no PS0: the DEBUG trap marks the
        # output start before the first command read after the prompt. PROMPT_COMMAND clears
        # the flag first, so an empty line marks nothing. A user DEBUG trap is left alone.
        __dt_before_command() {
            if ((__dt_waiting)) && [[ $BASH_COMMAND != __dt_before_prompt* ]]; then
                __dt_waiting=0
                printf '\e]133;C\a'
            fi
        }
        trap '__dt_before_command' DEBUG
    fi
fi
