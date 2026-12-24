#!/bin/sh
# Stands in for the `claude` that writes summaries, and counts how often it's asked.
cd "$CLAUDE_CONFIG_DIR" || exit 1
echo "$@" >>calls
env >env
cat >prompt
sleep "$(cat delay)" &
echo "$$ $!" >pids
wait
cat answer
