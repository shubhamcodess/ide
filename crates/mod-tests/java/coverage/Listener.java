package coverage;

import java.io.IOException;
import org.jacoco.agent.rt.IAgent;
import org.jacoco.agent.rt.RT;
import org.junit.platform.engine.TestExecutionResult;
import org.junit.platform.engine.TestSource;
import org.junit.platform.engine.support.descriptor.ClassSource;
import org.junit.platform.engine.support.descriptor.MethodSource;
import org.junit.platform.launcher.TestExecutionListener;
import org.junit.platform.launcher.TestIdentifier;

/** Writes what ran after each test, under the name of that test. */
public final class Listener implements TestExecutionListener {
    /** What ran outside of any test: setup, a Spring context. */
    private static final String OUTSIDE = "-";
    /** What ran while several tests ran at the same time. */
    private static final String SHARED = "~";

    private int active;
    private boolean mixed;

    @Override
    public synchronized void executionStarted(TestIdentifier id) {
        if (!id.isTest()) return;
        if (active++ == 0) {
            write(OUTSIDE);
            mixed = false;
        } else {
            mixed = true;
        }
    }

    @Override
    public synchronized void executionFinished(TestIdentifier id, TestExecutionResult result) {
        if (!id.isTest() || active == 0) return;
        active--;
        if (active == 0) write(mixed ? SHARED : name(id));
    }

    private static String name(TestIdentifier id) {
        TestSource s = id.getSource().orElse(null);
        String name;
        if (s instanceof MethodSource) {
            MethodSource m = (MethodSource) s;
            name = m.getClassName() + "#" + m.getMethodName();
        } else if (s instanceof ClassSource) {
            name = ((ClassSource) s).getClassName() + "#" + id.getDisplayName();
        } else {
            name = "#" + id.getDisplayName();
        }
        name = name.replaceAll("\\s+", " ");
        return name.length() > 1000 ? name.substring(0, 1000) : name;
    }

    private static void write(String name) {
        try {
            IAgent agent = RT.getAgent();
            agent.setSessionId(name);
            agent.dump(true);
            agent.setSessionId(OUTSIDE);
        } catch (IOException | RuntimeException e) {
            // A test never fails because of its coverage.
        }
    }
}
