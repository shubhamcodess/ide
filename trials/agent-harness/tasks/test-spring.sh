#!/bin/bash
# Compiles all modules and runs their tests. "check" as the first word only compiles.
cd "$(dirname "$0")" && rm -rf .out && mkdir -p .out && unset JAVA_TOOL_OPTIONS
CP="$(echo "$LIBS"/spring/jars/*.jar | tr ' ' ':')"
javac -parameters -nowarn -Xmaxerrs 10 -d .out -cp "$CP" $(find . -name '*.java' -not -path './.out/*') 2>&1 | sed "s#$PWD/##" ; [ "${PIPESTATUS[0]}" = 0 ] || exit 1
[ "$1" = check ] && exit 0
cp -r web/src/main/resources/. .out/
timeout 90 java -Xmx500m -XX:TieredStopAtLevel=1 -XX:+EnableDynamicAgentLoading -Xshare:auto -jar "$LIBS"/junit-platform-console-standalone-*.jar execute --disable-banner --disable-ansi-colors --details=none -cp ".out:$CP" --scan-classpath .out 2>&1 | grep -v '^\s*\(org\.\(junit\|springframework\|apache\)\|java.base\|jakarta\|\[\.\.\.\.\]\)\|^WARNING\|^Mockito is\|^OpenJDK 64\|warning: \[options\]' ; code="${PIPESTATUS[0]}"
[ "$code" = 0 ] && echo "All tests pass." ; exit "$code"
