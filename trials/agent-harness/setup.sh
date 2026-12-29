#!/bin/bash
# Fetches what the trial needs into one folder: setup.sh <folder>. Nothing is installed outside of it.
# Needs: python3, git, curl, a JDK 21 and Maven. The model and its server are chosen separately, see docs/harness-trial.md.
set -e
W="$(mkdir -p "$1" && cd "$1" && pwd)"; HERE="$(cd "$(dirname "$0")" && pwd)"; M=https://repo1.maven.org/maven2
mkdir -p "$W/lib/spring/jars" && cd "$W/lib"
for jar in org/junit/platform/junit-platform-console-standalone/1.10.0/junit-platform-console-standalone-1.10.0.jar \
  org/assertj/assertj-core/3.25.1/assertj-core-3.25.1.jar net/bytebuddy/byte-buddy/1.14.11/byte-buddy-1.14.11.jar org/json/json/20190722/json-20190722.jar; do
  [ -f "$(basename $jar)" ] || curl -sSfO "$M/$jar"
done
if [ ! -d kotlinc ]; then
  curl -sSfL -o kotlin.zip https://github.com/JetBrains/kotlin/releases/download/v2.1.0/kotlin-compiler-2.1.0.zip && unzip -q kotlin.zip && rm kotlin.zip
fi
[ -n "$(ls spring/jars)" ] || mvn -q -B -f "$HERE/tasks/spring-libraries.xml" dependency:copy-dependencies -DoutputDirectory="$W/lib/spring/jars"
[ -d "$W/polyglot-benchmark" ] || git clone -q --depth 1 https://github.com/Aider-AI/polyglot-benchmark.git "$W/polyglot-benchmark"
case "$(uname -sm)" in
  "Darwin arm64") P=aarch64-apple-darwin ;;
  "Darwin x86_64") P=x86_64-apple-darwin ;;
  "Linux aarch64") P=aarch64-unknown-linux-gnu ;;
  *) P=x86_64-unknown-linux-gnu ;;
esac
if [ ! -x "$W/goose" ]; then
  curl -sSfL -o "$W/goose.tar.bz2" "https://github.com/aaif-goose/goose/releases/download/v1.64.0/goose-$P.tar.bz2" && tar xjf "$W/goose.tar.bz2" -C "$W" && rm "$W/goose.tar.bz2"
fi
"$W/goose" --version; du -sh "$W"
