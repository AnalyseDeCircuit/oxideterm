# Copyright (C) 2026 AnalyseDeCircuit
# SPDX-License-Identifier: GPL-3.0-only
# The bootstrap joins these lines into one shell argument before any input is sent.
set +axv; set -f; unset HISTFILE payload block line encoded command_text token;
mode=$2;
# An external printf would expose the encoded payload in the process list.
[ "$(command -v printf)" = printf ] || exit 1;
if [ -t 0 ]; then
    stty raw -echo -echonl -icanon min 1 time 0 || exit 1;
    flags=$(LC_ALL=C stty -a) || exit 1;
    for required in -echo -echonl -icanon; do
        found=;
        for flag in $flags; do [ "${flag%;}" != "$required" ] || found=yes; done;
        [ "$found" = yes ] || exit 1;
    done;
fi;
decode() { printf "%s\n" "$1" | base64 -d; };
[ "$(decode T0s=)" = OK ] || exit 1;
wrap=-w;
[ "$(printf OK | base64 "$wrap" 480 2>/dev/null)" = T0s= ] || wrap=-b;
[ "$(printf OK | base64 "$wrap" 480)" = T0s= ] || exit 1;
command -v cat >/dev/null || exit 1;
if [ "$mode" = stream ]; then command -v dd >/dev/null || exit 1; fi;
printf "\nREADY-%s\n" "$1";
IFS= read -r encoded && token=$(decode "$encoded") && [ "${#token}" = 32 ] || exit 1;
printf "OK-%s\n" "$token";
IFS= read -r encoded && command_text=$(decode "$encoded") && [ -n "$command_text" ] || exit 1;

# Receive an entire mutation before launching its child. Binary input stays in a pipe.
if [ "$mode" = once ]; then
    IFS= read -r payload && decode "$payload" >/dev/null || exit 1;
fi;
feed() {
    if [ "$mode" = once ]; then decode "$payload";
    else while IFS= read -r payload; do
        decode "$payload" || exit 1;
        unset payload;
    done; fi;
};

# Each record fits in the POSIX minimum atomic pipe write. A streaming reader
# must flush an unterminated sudo prompt before waiting for the next read.
frame() {
    if [ "$mode" = stream ]; then
        while :; do
            block=$(dd bs=8192 count=1 2>/dev/null | base64 "$wrap" 480) || { printf "!\n" >&3; exit 1; };
            [ -n "$block" ] || break;
            printf "%s\n" "$block";
        done;
    else base64 "$wrap" 480 || printf "!\n" >&3; fi |
    while IFS= read -r line || [ -n "$line" ]; do
        [ -z "$line" ] || printf "%s%s\n" "$1" "$line" || exit 1;
    done;
};

# FD 3 serializes the two tagged pipes. FD 4 carries only the child status,
# which must reach the client after both encoders have drained.
run() {
    unset payload;
    code=$(
        exec 4>&1;
        { { /bin/sh -c "$command_text" 2>&1 >&5 3>&- 4>&- 5>&-; printf "%d" "$?" >&4; } |
            frame E >&3; } 5>&1 | frame O >&3;
    );
    printf "X%s\n" "$code";
};
feed | run 3>&1 | cat;
