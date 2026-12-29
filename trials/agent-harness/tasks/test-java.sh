#!/bin/bash
# Compiles the project and runs its tests. "check" as the first word only compiles.
cd "$(dirname "$0")" && rm -rf .out && mkdir -p .out && unset JAVA_TOOL_OPTIONS
CP="$(echo "$LIBS"/*.jar | tr ' ' ':')"
javac -nowarn -Xmaxerrs 10 -d .out -cp "$CP" $(find . -name '*.java' -not -path './.out/*') 2>&1 | sed "s#$PWD/##" ; [ "${PIPESTATUS[0]}" = 0 ] || exit 1
[ "$1" = check ] && exit 0
timeout 60 java -Xmx400m -jar "$LIBS"/junit-platform-console-standalone-*.jar execute --disable-banner --disable-ansi-colors --details=none -cp ".out:$CP" --scan-classpath .out 2>&1 | grep -v '^\s*\(org.junit\|java.base\|\[\.\.\.\]\)' ; code="${PIPESTATUS[0]}"
[ "$code" = 0 ] && echo "All tests pass." ; exit "$code"
