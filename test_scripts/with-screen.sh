#!/bin/zsh
# usage: with-screen.sh <command> [arguments...]
# Runs a command that shows windows or takes captures while no other such command runs: captures
# need the key window, so two at once spoil each other. The lock is freed when the command ends.
exec /usr/bin/lockf -k "$HOME/.cache/untype-2/screen.lock" "$@"
