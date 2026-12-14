#!/usr/bin/env bash

case "${PLURIMAIL_LANG:-}" in
    en|tr|es|de|fr) paket_dili=$PLURIMAIL_LANG ;;
    auto)
        paket_locale=${LC_ALL:-${LC_MESSAGES:-${LANG:-C}}}
        paket_locale=${paket_locale%%[.@]*}
        paket_locale=${paket_locale,,}
        if [[ $paket_locale =~ ^(en|tr|es|de|fr)([-_]latn)?([-_]([a-z]{2}|[0-9]{3}))?$ ]]; then
            paket_dili=${BASH_REMATCH[1]}
        else
            paket_dili=en
        fi
        ;;
    *) paket_dili=en ;;
esac

paket_metin() {
    if [[ $# -ne 5 ]]; then
        printf 'paket_metin: five texts are required\n' >&2
        return 1
    fi
    case $paket_dili in
        tr) printf '%s\n' "$2" ;;
        es) printf '%s\n' "$3" ;;
        de) printf '%s\n' "$4" ;;
        fr) printf '%s\n' "$5" ;;
        *) printf '%s\n' "$1" ;;
    esac
}
