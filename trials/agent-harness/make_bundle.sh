#!/bin/bash
# Packs the trial into one zip that runs by itself on a Mac: make_bundle.sh <folder for the zip>
set -e
# The libraries of the tasks come from the folder that setup.sh filled: make_bundle.sh <folder for the zip> <that folder>
HERE="$(cd "$(dirname "$0")" && pwd)"; OUT="$(cd "$1" && pwd)"; T="$(mktemp -d)"; B="$T/harness-trial"
mkdir -p "$B/kit"
cp "$HERE/trial.py" "$HERE/START-HERE.txt" "$B/"
for f in acp.py box.py home.py run.py long.py scripted_model.py plumbing.py layers tasks; do cp -R "$HERE/$f" "$B/kit/"; done
mkdir -p "$B/kit/jars/spring/jars"; cp "$2"/lib/*.jar "$B/kit/jars/"; cp "$2"/lib/spring/jars/*.jar "$B/kit/jars/spring/jars/"
find "$B" -name __pycache__ -prune -exec rm -rf {} +
rm -f "$B/kit/tasks/spring_reference.py" "$B/kit/tasks/spring-libraries.xml" "$B/kit/plumbing.py" "$OUT/harness-trial.zip"
rm -rf "$B"/kit/tasks/own/*/reference
(cd "$T" && zip -q -r "$OUT/harness-trial.zip" harness-trial) && rm -rf "$T" && ls -la "$OUT/harness-trial.zip"
