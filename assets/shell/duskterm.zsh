# DuskTerm shell integration for zsh. Loaded through a temporary ZDOTDIR, it never edits user files.
if [[ -n "${DUSKTERM_ZDOTDIR+x}" ]]; then
    ZDOTDIR=$DUSKTERM_ZDOTDIR
    unset DUSKTERM_ZDOTDIR
else
    unset ZDOTDIR
fi
if [[ -r "${ZDOTDIR:-$HOME}/.zshenv" ]]; then source "${ZDOTDIR:-$HOME}/.zshenv"; fi

if [[ -o interactive && -z "${__DUSKTERM_LOADED:-}" ]]; then
    typeset -g __DUSKTERM_LOADED=1
    typeset -gi __dt_started=0
    autoload -Uz add-zsh-hook

    __dt_precmd() {
        local exit_status=$?
        if (( __dt_started )); then printf '\e]133;D;%s\a' "$exit_status"; fi
        __dt_started=1
        local encoded= char index
        local LC_ALL=C
        for (( index = 1; index <= ${#PWD}; index++ )); do
            char=$PWD[index]
            case $char in
                [a-zA-Z0-9/._~-]) encoded+=$char ;;
                *) encoded+=$(printf '%%%02X' "'$char") ;;
            esac
        done
        printf '\e]7;file://%s%s\a' "${HOST:-localhost}" "$encoded"
        printf '\e]133;A\a'
        local mark=$'%{\e]133;B\a%}'
        PS1=${PS1%"$mark"}$mark
    }

    __dt_preexec() {
        printf '\e]133;C\a'
    }

    add-zsh-hook precmd __dt_precmd
    add-zsh-hook preexec __dt_preexec
fi
