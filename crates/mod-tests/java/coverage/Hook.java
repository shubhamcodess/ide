package coverage;

import java.io.File;
import java.lang.instrument.Instrumentation;
import java.util.jar.JarFile;

/**
 * Started with the JVM of the tests, after the coverage agent. Adds the
 * listener to the class path only where the JUnit Platform and the agent are
 * there to be used, so that any other project runs as it always does.
 */
public final class Hook {
    private Hook() {}

    public static void premain(String listener, Instrumentation inst) {
        try {
            ClassLoader app = ClassLoader.getSystemClassLoader();
            Class.forName("org.junit.platform.launcher.TestExecutionListener", false, app);
            Class.forName("org.jacoco.agent.rt.RT", false, app);
            inst.appendToSystemClassLoaderSearch(new JarFile(new File(listener)));
        } catch (Throwable e) {
            // Coverage still works; only which test ran a line stays unknown.
        }
    }
}
