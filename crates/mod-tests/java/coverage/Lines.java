package coverage;

import java.io.BufferedInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.PrintStream;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import org.jacoco.cli.internal.core.analysis.Analyzer;
import org.jacoco.cli.internal.core.analysis.CoverageBuilder;
import org.jacoco.cli.internal.core.analysis.ISourceFileCoverage;
import org.jacoco.cli.internal.core.data.ExecutionData;
import org.jacoco.cli.internal.core.data.ExecutionDataReader;
import org.jacoco.cli.internal.core.data.ExecutionDataStore;
import org.jacoco.cli.internal.core.data.ISessionInfoVisitor;
import org.jacoco.cli.internal.core.data.IExecutionDataVisitor;
import org.jacoco.cli.internal.core.data.SessionInfo;
import org.jacoco.cli.internal.core.internal.data.CRC64;

/**
 * Which test ran which line of one source file.
 *
 * Arguments: the execution data, the package (`a/b`), the source file's name,
 * then its class files. Writes one line per test: its name, a tab, and the
 * lines it ran (`3-9,12`).
 */
public final class Lines {
    private Lines() {}

    public static void main(String[] args) throws IOException {
        final Map<Long, byte[]> classes = new LinkedHashMap<>();
        for (int i = 3; i < args.length; i++) {
            byte[] b = Files.readAllBytes(new File(args[i]).toPath());
            classes.put(CRC64.classId(b), b);
        }
        final Map<String, ExecutionDataStore> tests = new TreeMap<>();
        final String[] now = {"-"};
        try (InputStream in = new BufferedInputStream(new FileInputStream(args[0]))) {
            ExecutionDataReader r = new ExecutionDataReader(in);
            r.setSessionInfoVisitor(
                    new ISessionInfoVisitor() {
                        @Override
                        public void visitSessionInfo(SessionInfo info) {
                            now[0] = info.getId();
                        }
                    });
            r.setExecutionDataVisitor(
                    new IExecutionDataVisitor() {
                        @Override
                        public void visitClassExecution(ExecutionData d) {
                            if (!classes.containsKey(d.getId())) return;
                            ExecutionDataStore s = tests.get(now[0]);
                            if (s == null) tests.put(now[0], s = new ExecutionDataStore());
                            s.put(d);
                        }
                    });
            r.read();
        }
        PrintStream out = new PrintStream(System.out, false, "UTF-8");
        // Many tests run the same way through a file: that is read once.
        Map<List<Object>, String> seen = new HashMap<>();
        for (Map.Entry<String, ExecutionDataStore> t : tests.entrySet()) {
            List<Object> key = new ArrayList<>();
            for (Long id : classes.keySet()) {
                ExecutionData d = t.getValue().get(id);
                key.add(d == null ? "" : java.util.Arrays.toString(d.getProbes()));
            }
            String lines = seen.get(key);
            if (lines == null) seen.put(key, lines = ran(t.getValue(), classes, args));
            if (!lines.isEmpty()) out.print(t.getKey() + "\t" + lines + "\n");
        }
        out.flush();
    }

    private static String ran(ExecutionDataStore s, Map<Long, byte[]> classes, String[] args)
            throws IOException {
        CoverageBuilder b = new CoverageBuilder();
        Analyzer a = new Analyzer(s, b);
        for (byte[] c : classes.values()) a.analyzeClass(c, args[2]);
        StringBuilder out = new StringBuilder();
        for (ISourceFileCoverage f : b.getSourceFiles()) {
            if (!f.getName().equals(args[2]) || !f.getPackageName().equals(args[1])) continue;
            for (int n = f.getFirstLine(); n >= 0 && n <= f.getLastLine(); n++) {
                if (f.getLine(n).getInstructionCounter().getCoveredCount() == 0) continue;
                int from = n;
                while (n < f.getLastLine()
                        && f.getLine(n + 1).getInstructionCounter().getCoveredCount() > 0) n++;
                out.append(out.length() == 0 ? "" : ",").append(from);
                if (n > from) out.append('-').append(n);
            }
        }
        return out.toString();
    }
}
