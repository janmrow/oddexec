#!/bin/sh
set -eu

test -f input.txt
case "$PWD" in
    *'work space')
        printf '%s\n' 'The input directory contains a space' >&2
        exit 7
        ;;
esac
cat input.txt
