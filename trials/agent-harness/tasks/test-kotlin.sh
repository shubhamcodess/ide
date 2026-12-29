#!/bin/bash
# Compiles the project and runs its tests. "check" as the first word only compiles.
cd "$(dirname "$0")" && rm -rf .out && mkdir -p .out/tmp && unset JAVA_TOOL_OPTIONS
T="-Djava.io.tmpdir=$PWD/.out/tmp -XX:-UsePerfData"
CP="$(echo "$LIBS"/*.jar | tr ' ' ':')"
JAVA_OPTS="$T -Xmx700m -XX:+UseSerialGC -XX:TieredStopAtLevel=1" "$LIBS"/kotlinc/bin/kotlinc -nowarn -d .out -cp "$CP" src 2>&1 | sed "s#$PWD/##" ; [ "${PIPESTATUS[0]}" = 0 ] || exit 1
[ "$1" = check ] && exit 0
java $T -Xmx400m -jar "$LIBS"/junit-platform-console-standalone-*.jar execute --disable-banner --disable-ansi-colors --details=none --config junit.jupiter.execution.timeout.default=20s --config junit.jupiter.execution.timeout.thread.mode.default=SEPARATE_THREAD -cp ".out:$LIBS/kotlinc/lib/kotlin-stdlib.jar:$CP" --scan-classpath .out 2>&1 | grep -vE '^[[:space:]]*(org.junit|java.base|\[\.\.\.\.\])' ; code="${PIPESTATUS[0]}"
[ "$code" = 0 ] && echo "All tests pass." ; exit "$code"
