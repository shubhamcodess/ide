import java.io.*;
import java.math.BigDecimal;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Paths;
import java.sql.*;
import java.util.*;
import java.util.concurrent.*;

/**
 * Talks to databases with the JDBC drivers the projects have. One process for all connections.
 *
 * <p>Frames on stdin: a count, then as many strings (length, UTF-8). The first is the number of the
 * request, the second what to do. Answers on stdout: length, then one JSON object. Passwords come
 * only by stdin and are never written anywhere.
 */
public final class Helper {
    private static final int CELL = 4096;
    private static final String NONE = "\0";
    private static final long CURSOR_MS = 60_000;
    private static final long IDLE_MS = 300_000;

    private static final Map<String, Conn> CONNS = new ConcurrentHashMap<>();
    private static final Map<String, Driver> DRIVERS = new ConcurrentHashMap<>();
    private static DataOutputStream out;

    /** One database. Everything on it runs in one thread, one after another; only a stop comes from outside. */
    private static final Set<String> FILE_WIDE = Set.of("journal_mode", "auto_vacuum", "page_size", "encoding",
            "user_version", "application_id", "schema_version", "wal_autocheckpoint", "locking_mode", "open_mode", "mode");

    private static final class Conn {
        final ThreadPoolExecutor line =
                new ThreadPoolExecutor(1, 1, 5, TimeUnit.SECONDS, new LinkedBlockingQueue<>());
        volatile Connection sql;
        volatile Statement running;
        volatile String asked = "";
        volatile String stopped = NONE;
        ResultSet rows;
        Statement rowsOf;
        volatile long used = System.currentTimeMillis();
        boolean postgres;
        boolean mysql;
        /** SQLite: read only from its opening on, so a write needs a connection of its own. */
        boolean sqlite;
        Driver driver;
        String url;
        Properties given;
        /** For going on in a result that was let go: what was asked, and how many rows came. */
        String text = "";
        long came;
        /** How many rows an export wrote until now; read from outside. */
        volatile long wrote;

        Conn() {
            line.allowCoreThreadTimeOut(true);
        }

        void drop() {
            quiet(rows);
            quiet(rowsOf);
            rows = null;
            rowsOf = null;
            try {
                if (sql != null && !sql.getAutoCommit()) sql.rollback();
            } catch (SQLException e) {
                // The connection is gone; the next use says so.
            }
        }
    }

    public static void main(String[] args) throws IOException {
        out = new DataOutputStream(new BufferedOutputStream(new FileOutputStream(FileDescriptor.out), 1 << 16));
        // A driver that prints must not break the frames.
        System.setOut(System.err);
        DriverManager.setLoginTimeout(10);
        Thread sweep = new Thread(Helper::sweep, "sweep");
        sweep.setDaemon(true);
        sweep.start();
        DataInputStream in = new DataInputStream(new BufferedInputStream(System.in));
        try {
            while (true) {
                String[] f = new String[in.readInt()];
                for (int i = 0; i < f.length; i++) {
                    byte[] b = new byte[in.readInt()];
                    in.readFully(b);
                    f[i] = new String(b, StandardCharsets.UTF_8);
                }
                take(f);
            }
        } catch (EOFException e) {
            // The IDE is gone or done with us.
        }
        for (Conn c : CONNS.values()) quiet(c.sql);
        System.exit(0);
    }

    private static void take(String[] f) {
        String id = f[0], what = f[1], key = f[2];
        if (what.equals("stop")) {
            Conn c = CONNS.get(key);
            boolean hit = false;
            if (c != null) {
                // One that still waits for its turn is not begun then.
                c.stopped = f[3];
                Statement s = c.running;
                if (s != null && c.asked.equals(f[3])) {
                    try {
                        s.cancel();
                        hit = true;
                    } catch (SQLException e) {
                        // Not every driver can.
                    }
                }
            }
            say(id, "{\"stopped\":" + hit + "}");
            return;
        }
        if (what.equals("wrote")) {
            Conn c = CONNS.get(key);
            say(id, "{\"rows\":" + (c == null ? 0 : c.wrote) + "}");
            return;
        }
        Conn c = CONNS.computeIfAbsent(key, k -> new Conn());
        c.line.execute(() -> {
            try {
                say(id, act(c, key, what, f));
            } catch (SQLException e) {
                boolean stop = !c.asked.isEmpty() && c.asked.equals(c.stopped);
                c.drop();
                fail(id, e, stop);
            } catch (Throwable e) {
                c.drop();
                fail(id, e, false);
            } finally {
                c.running = null;
                if (c.asked.equals(c.stopped)) c.stopped = NONE;
                c.asked = "";
                c.used = System.currentTimeMillis();
            }
        });
    }

    private static String act(Conn c, String key, String what, String[] f) throws Exception {
        switch (what) {
            case "open":
                return open(c, f);
            case "close":
                c.drop();
                quiet(c.sql);
                CONNS.remove(key);
                return "{}";
            case "tables":
                return tables(c, f[3]);
            case "table":
                return table(c, f[3], f[4]);
            case "catalog":
                return catalog(c, f);
            case "export":
                return export(c, f[3], f[4], f[5], f[6], f[7], f[8]);
            case "query":
                return query(c, f[3], f[4], Integer.parseInt(f[5]), Integer.parseInt(f[6]));
            case "peek":
                return peek(c, f[3]);
            case "more":
                return more(c, f[3], Integer.parseInt(f[4]));
            case "write":
                return write(c, f);
            default:
                throw new IOException("unknown request");
        }
    }

    // --------------------------------------------------------------- connect

    /** jars, class of the driver (or empty), url, user, password. */
    private static String open(Conn c, String[] f) throws Exception {
        if (c.sql != null) {
            c.drop();
            quiet(c.sql);
        }
        Driver d = driver(f[3], f[4], f[5]);
        Properties p = new Properties();
        if (!f[6].isEmpty()) p.setProperty("user", f[6]);
        if (!f[7].isEmpty()) p.setProperty("password", f[7]);
        if (f[5].startsWith("jdbc:postgresql:")) {
            p.setProperty("connectTimeout", "10");
            p.setProperty("ApplicationName", "database window");
            // Few rows at a time when they are wide: this process is small.
            p.setProperty("adaptiveFetch", "true");
            // Without a limit narrow rows would come by the hundred thousand.
            p.setProperty("adaptiveFetchMaximum", "500");
            p.setProperty("maxResultBuffer", "32M");
        } else if (f[5].startsWith("jdbc:mysql:")) {
            p.setProperty("connectTimeout", "10000");
        } else if (f[5].startsWith("jdbc:mariadb:")) {
            p.setProperty("connectTimeout", "10000");
        } else if (f[5].startsWith("jdbc:oracle:")) {
            p.setProperty("oracle.net.CONNECT_TIMEOUT", "10000");
        } else if (f[5].startsWith("jdbc:sqlserver:")) {
            p.setProperty("loginTimeout", "10");
        }
        c.sqlite = f[5].startsWith("jdbc:sqlite:");
        c.driver = d;
        c.url = f[5];
        c.given = p;
        if (c.sqlite) {
            // The driver takes this only now. It also keeps SQLite from making a file that is not there.
            p = new Properties();
            p.putAll(c.given);
            p.setProperty("open_mode", "1");
        }
        if (c.sqlite) c.url = plain(f[5]);
        Connection s = d.connect(c.url, p);
        if (s == null) throw new SQLException("this driver does not know the address");
        c.sql = s;
        DatabaseMetaData m = s.getMetaData();
        c.postgres = "PostgreSQL".equals(m.getDatabaseProductName());
        c.mysql = f[5].startsWith("jdbc:mysql:") || f[5].startsWith("jdbc:mariadb:");
        // The whole session is read only, not one transaction: a second net below the check of the
        // IDE. PostgreSQL's driver has a setting for it that does not hold after a `commit`.
        if (c.postgres) tell(s, "set session characteristics as transaction read only");
        else if (c.mysql) tell(s, "set session transaction read only");
        s.setAutoCommit(false);
        String schema = null, catalog = null;
        try {
            schema = s.getSchema();
            catalog = s.getCatalog();
        } catch (SQLException | AbstractMethodError e) {
            // Older drivers have no schema.
        }
        s.rollback();
        return "{\"product\":" + str(m.getDatabaseProductName()) + ",\"version\":" + str(m.getDatabaseProductVersion())
                + ",\"driver\":" + str(m.getDriverName() + " " + m.getDriverVersion()) + ",\"schema\":" + str(schema)
                + ",\"catalog\":" + str(catalog) + ",\"quote\":" + str(m.getIdentifierQuoteString()) + "}";
    }

    /** Some drivers refuse to be told again while a result is open. */
    private static void reads(Connection s) throws SQLException {
        if (!s.isReadOnly()) s.setReadOnly(true);
    }

    private static void tell(Connection s, String sql) throws SQLException {
        try (Statement st = s.createStatement()) {
            st.execute(sql);
        }
    }

    private static Driver driver(String jars, String named, String url) throws Exception {
        String key = jars + "|" + named;
        Driver have = DRIVERS.get(key);
        if (have != null) return have;
        List<URL> urls = new ArrayList<>();
        for (String j : jars.split(File.pathSeparator)) if (!j.isEmpty()) urls.add(Paths.get(j).toUri().toURL());
        // Its own loader for each set of jars: two projects can have two versions.
        URLClassLoader loader = new URLClassLoader(urls.toArray(new URL[0]), ClassLoader.getPlatformClassLoader());
        Driver found = null;
        if (!named.isEmpty()) {
            found = (Driver) Class.forName(named, true, loader).getDeclaredConstructor().newInstance();
        } else {
            for (Driver d : ServiceLoader.load(Driver.class, loader)) {
                if (d.acceptsURL(url)) {
                    found = d;
                    break;
                }
            }
        }
        if (found == null) throw new SQLException("no driver for this address among the libraries of the project");
        DRIVERS.put(key, found);
        return found;
    }

    /** What a service asks of its SQLite file at its start changes the file: not for one that looks. */
    private static String plain(String url) {
        int at = url.indexOf('?');
        if (at < 0) return url;
        StringBuilder b = new StringBuilder();
        for (String part : url.substring(at + 1).split("&")) {
            String name = part.split("=", 2)[0].trim().toLowerCase(Locale.ROOT);
            if (FILE_WIDE.contains(name)) continue;
            b.append(b.length() == 0 ? '?' : '&').append(part);
        }
        return url.substring(0, at) + b;
    }

    private static Connection live(Conn c) throws SQLException {
        if (c.sql == null) throw new SQLException("not connected", "08003");
        return c.sql;
    }

    // ---------------------------------------------------------------- browse

    private static String tables(Conn c, String schema) throws SQLException {
        // The rows that are open stay so: they are read on beside this.
        if (c.mysql) c.drop();
        Connection s = live(c);
        reads(s);
        StringBuilder b = new StringBuilder("{\"tables\":[");
        String sep = "";
        // MySQL calls its databases catalogs and has no schemas.
        boolean catalogs = !s.getMetaData().supportsSchemasInTableDefinitions();
        try (ResultSet r = s.getMetaData().getTables(catalogs ? or(schema) : s.getCatalog(), catalogs ? null : or(schema), "%",
                new String[] {"TABLE", "VIEW", "MATERIALIZED VIEW", "PARTITIONED TABLE", "BASE TABLE", "FOREIGN TABLE"})) {
            while (r.next()) {
                b.append(sep).append("{\"schema\":").append(str(r.getString(catalogs ? 1 : 2))).append(",\"name\":")
                        .append(str(r.getString(3))).append(",\"kind\":").append(str(r.getString(4)))
                        .append(",\"note\":").append(str(r.getString(5))).append('}');
                sep = ",";
            }
        }
        if (c.rows == null) s.rollback();
        return b.append("]}").toString();
    }

    private static String table(Conn c, String schema, String name) throws SQLException {
        // The rows that are open stay so: they are read on beside this.
        if (c.mysql) c.drop();
        Connection s = live(c);
        reads(s);
        DatabaseMetaData m = s.getMetaData();
        boolean catalogs = !m.supportsSchemasInTableDefinitions();
        String cat = catalogs ? or(schema) : s.getCatalog(), sch = catalogs ? null : or(schema);
        String esc = m.getSearchStringEscape();
        StringBuilder b = new StringBuilder("{\"columns\":[");
        String sep = "";
        try (ResultSet r = m.getColumns(cat, sch == null ? null : like(sch, esc), like(name, esc), "%")) {
            while (r.next()) {
                b.append(sep).append("{\"name\":").append(str(r.getString("COLUMN_NAME"))).append(",\"type\":")
                        .append(str(r.getString("TYPE_NAME"))).append(",\"size\":").append(r.getInt("COLUMN_SIZE"))
                        .append(",\"scale\":").append(r.getInt("DECIMAL_DIGITS")).append(",\"null\":")
                        .append(r.getInt("NULLABLE") != DatabaseMetaData.columnNoNulls).append(",\"default\":")
                        .append(str(r.getString("COLUMN_DEF"))).append(",\"note\":").append(str(r.getString("REMARKS")))
                        .append('}');
                sep = ",";
            }
        }
        b.append("],\"key\":[");
        TreeMap<Integer, String> key = new TreeMap<>();
        try (ResultSet r = m.getPrimaryKeys(cat, sch, name)) {
            while (r.next()) key.put(r.getInt("KEY_SEQ"), r.getString("COLUMN_NAME"));
        }
        sep = "";
        for (String k : key.values()) {
            b.append(sep).append(str(k));
            sep = ",";
        }
        b.append("],\"refers\":[");
        try (ResultSet r = m.getImportedKeys(cat, sch, name)) {
            refs(b, r, "PK", catalogs);
        }
        b.append("],\"referred\":[");
        try (ResultSet r = m.getExportedKeys(cat, sch, name)) {
            refs(b, r, "FK", catalogs);
        }
        b.append("],\"indexes\":[");
        sep = "";
        try (ResultSet r = m.getIndexInfo(cat, sch, name, false, true)) {
            while (r.next()) {
                if (r.getString("INDEX_NAME") == null) continue;
                b.append(sep).append("{\"name\":").append(str(r.getString("INDEX_NAME"))).append(",\"column\":")
                        .append(str(r.getString("COLUMN_NAME"))).append(",\"unique\":").append(!r.getBoolean("NON_UNIQUE"))
                        .append('}');
                sep = ",";
            }
        } catch (SQLException e) {
            // Views have none, and some databases say so with an error.
        }
        if (c.rows == null) s.rollback();
        return b.append("]}").toString();
    }

    /**
     * Several questions about what the database has, from f[3] on. One that is refused, for lack of a
     * right or in an older version, says so and takes nothing from the others.
     */
    private static String catalog(Conn c, String[] f) throws Exception {
        if (c.mysql) c.drop();
        Connection s = live(c);
        reads(s);
        boolean marks = s.getMetaData().supportsSavepoints();
        StringBuilder b = new StringBuilder("{\"answers\":[");
        for (int q = 3; q < f.length; q++) {
            if (q > 3) b.append(',');
            int begin = b.length();
            // Rows that are open would go with the transaction that an error ends.
            Savepoint mark = marks ? s.setSavepoint() : null;
            try (Statement st = s.createStatement()) {
                if (!c.sqlite) st.setQueryTimeout(30);
                c.running = st;
                b.append("{\"columns\":[");
                try (ResultSet r = st.executeQuery(f[q])) {
                    ResultSetMetaData m = r.getMetaData();
                    int cols = m.getColumnCount(), n = 0;
                    for (int i = 1; i <= cols; i++) b.append(i > 1 ? "," : "").append(str(m.getColumnLabel(i)));
                    b.append("],\"rows\":[");
                    while (n < 20_000 && b.length() < 8_000_000 && r.next()) {
                        b.append(n++ > 0 ? ",[" : "[");
                        for (int i = 1; i <= cols; i++) {
                            if (i > 1) b.append(',');
                            String v = r.getString(i);
                            b.append(str(v != null && v.length() > 1_000_000 ? v.substring(0, 1_000_000) : v));
                        }
                        b.append(']');
                    }
                    b.append("],\"more\":").append((n >= 20_000 || b.length() >= 8_000_000) && r.next()).append('}');
                }
            } catch (SQLException e) {
                b.setLength(begin);
                b.append("{\"error\":").append(str(String.valueOf(e.getMessage()))).append('}');
                if (mark != null) s.rollback(mark);
                else c.drop();
                if (s.isClosed()) throw e;
            } finally {
                c.running = null;
            }
        }
        if (c.rows == null) s.rollback();
        return b.append("]}").toString();
    }

    private static void refs(StringBuilder b, ResultSet r, String far, boolean catalogs) throws SQLException {
        String sep = "";
        while (r.next()) {
            b.append(sep).append("{\"name\":").append(str(r.getString("FK_NAME"))).append(",\"schema\":")
                    .append(str(r.getString(far + "TABLE_" + (catalogs ? "CAT" : "SCHEM")))).append(",\"table\":")
                    .append(str(r.getString(far + "TABLE_NAME"))).append(",\"column\":").append(str(r.getString("FKCOLUMN_NAME")))
                    .append(",\"to\":").append(str(r.getString("PKCOLUMN_NAME"))).append('}');
            sep = ",";
        }
    }

    private static String like(String name, String esc) {
        if (esc == null || esc.isEmpty()) return name;
        return name.replace(esc, esc + esc).replace("_", esc + "_").replace("%", esc + "%");
    }

    // ----------------------------------------------------------------- query

    /** Reads only. Whatever the statement did is taken back at the end as well. */
    private static String query(Conn c, String asked, String sql, int limit, int seconds) throws Exception {
        c.drop();
        c.asked = asked;
        c.text = sql;
        c.came = 0;
        Connection s = live(c);
        s.setAutoCommit(false);
        reads(s);
        if (c.postgres) {
            // PostgreSQL lets a transaction turn itself writable until its first query.
            tell(s, "select 1");
        }
        long t = System.nanoTime();
        Statement st = s.createStatement(ResultSet.TYPE_FORWARD_ONLY, ResultSet.CONCUR_READ_ONLY);
        c.rowsOf = st;
        // PostgreSQL's driver begins with a few: how wide the rows are is known only then.
        int first = c.postgres ? 50 : 500;
        st.setFetchSize(s.getMetaData().getURL().startsWith("jdbc:mysql:") ? Integer.MIN_VALUE : Math.min(limit, first));
        // SQLite takes it for how long to wait for a file that is locked.
        if (seconds > 0 && !c.sqlite) st.setQueryTimeout(seconds);
        if (asked.equals(c.stopped)) throw new SQLException("stopped", "57014");
        c.running = st;
        if (!st.execute(sql)) {
            int n = st.getUpdateCount();
            c.drop();
            return "{\"columns\":[],\"rows\":[],\"more\":false,\"changed\":" + n + ",\"ms\":" + ms(t) + "}";
        }
        c.rows = st.getResultSet();
        ResultSetMetaData m = c.rows.getMetaData();
        StringBuilder b = new StringBuilder("{\"columns\":[");
        for (int i = 1; i <= m.getColumnCount(); i++) {
            if (i > 1) b.append(',');
            b.append("{\"name\":").append(str(m.getColumnLabel(i))).append(",\"type\":").append(str(m.getColumnTypeName(i)))
                    .append(",\"kind\":\"").append(kind(m.getColumnType(i))).append("\",\"table\":").append(str(table(m, i)))
                    .append('}');
        }
        b.append("],");
        page(c, b, limit);
        return b.append(",\"ms\":").append(ms(t)).append('}').toString();
    }

    /** One long value whole, beside the result that is open. */
    private static String peek(Conn c, String sql) throws Exception {
        // MySQL has one result at a time on a connection.
        if (c.mysql) c.drop();
        Connection s = live(c);
        reads(s);
        try (Statement st = s.createStatement()) {
            st.setMaxRows(1);
            if (!c.sqlite) st.setQueryTimeout(30);
            c.running = st;
            StringBuilder b = new StringBuilder("{\"value\":");
            try (ResultSet r = st.executeQuery(sql)) {
                if (r.next()) cell(b, r, 1, r.getMetaData().getColumnType(1), 1_000_000);
                else b.append("null");
            }
            if (c.rows == null) s.rollback();
            return b.append('}').toString();
        }
    }

    private static String more(Conn c, String asked, int limit) throws Exception {
        c.asked = asked;
        long t = System.nanoTime();
        if (c.rows == null && c.sqlite && !c.text.isEmpty()) {
            Statement st = live(c).createStatement();
            c.rowsOf = st;
            c.running = st;
            c.rows = st.executeQuery(c.text);
            for (long i = 0; i < c.came && c.rows.next(); i++) {
                // Seen before.
            }
        }
        if (c.rows == null) throw new SQLException("the result was closed; run the query again", "24000");
        c.running = c.rowsOf;
        StringBuilder b = new StringBuilder("{");
        page(c, b, limit);
        return b.append(",\"ms\":").append(ms(t)).append('}').toString();
    }

    /**
     * All rows of a query into a file, whole values, a few rows in memory at a time. It has a connection
     * of its own, so that the window goes on. The writer of the page (`writeOut`) gives the same text.
     */
    private static String export(Conn c, String asked, String sql, String file, String form, String into, String engine)
            throws Exception {
        c.drop();
        c.asked = asked;
        c.wrote = 0;
        Connection s = live(c);
        reads(s);
        if (c.postgres) tell(s, "select 1");
        long t = System.nanoTime();
        try (Statement st = s.createStatement(ResultSet.TYPE_FORWARD_ONLY, ResultSet.CONCUR_READ_ONLY)) {
            st.setFetchSize(c.url.startsWith("jdbc:mysql:") ? Integer.MIN_VALUE : c.postgres ? 50 : 500);
            if (asked.equals(c.stopped)) throw new SQLException("stopped", "57014");
            c.running = st;
            try (ResultSet r = st.executeQuery(sql);
                    Writer w = new BufferedWriter(
                            new OutputStreamWriter(new FileOutputStream(file), StandardCharsets.UTF_8), 1 << 16)) {
                ResultSetMetaData m = r.getMetaData();
                int cols = m.getColumnCount();
                String[] names = new String[cols], kinds = new String[cols], types = new String[cols];
                int[] sql_types = new int[cols];
                String q = s.getMetaData().getIdentifierQuoteString().trim();
                for (int i = 0; i < cols; i++) {
                    names[i] = m.getColumnLabel(i + 1);
                    types[i] = m.getColumnTypeName(i + 1);
                    sql_types[i] = m.getColumnType(i + 1);
                    kinds[i] = kind(sql_types[i]);
                }
                Out o = new Out(w, form, names, kinds, types, into, q, engine);
                while (r.next()) {
                    // Not every driver ends a result when its statement is stopped.
                    if (asked.equals(c.stopped)) throw new SQLException("stopped", "57014");
                    String[] v = new String[cols];
                    for (int i = 0; i < cols; i++) v[i] = all(r, i + 1, sql_types[i]);
                    o.row(v);
                    c.wrote++;
                }
                o.end();
            }
        }
        s.rollback();
        return "{\"rows\":" + c.wrote + ",\"ms\":" + ms(t) + "}";
    }

    /** A value, whole. */
    private static String all(ResultSet r, int i, int type) throws Exception {
        switch (type) {
            case Types.BLOB: case Types.BINARY: case Types.VARBINARY: case Types.LONGVARBINARY: {
                try (InputStream in = r.getBinaryStream(i)) {
                    if (in == null) return null;
                    StringBuilder x = new StringBuilder("0x");
                    byte[] some = new byte[8192];
                    for (int n; (n = in.read(some)) > 0; ) {
                        for (int k = 0; k < n; k++)
                            x.append(Character.forDigit(some[k] >> 4 & 15, 16)).append(Character.forDigit(some[k] & 15, 16));
                    }
                    return x.toString();
                }
            }
            case Types.CLOB: case Types.NCLOB: {
                Clob k = r.getClob(i);
                return k == null ? null : k.getSubString(1, (int) Math.min(Integer.MAX_VALUE, k.length()));
            }
            case Types.DECIMAL: case Types.NUMERIC:
                try {
                    BigDecimal d = r.getBigDecimal(i);
                    return d == null ? null : d.toPlainString();
                } catch (SQLException | NumberFormatException e) {
                    return r.getString(i);
                }
            default:
                return r.getString(i);
        }
    }

    /** Rows as text in one of the forms; the same as `writeOut` in the page. */
    private static final class Out {
        private static final java.util.regex.Pattern NUMBER =
                java.util.regex.Pattern.compile("-?(0|[1-9]\\d*)(\\.\\d+)?([eE][+-]?\\d+)?");
        private static final java.util.regex.Pattern LOOSE =
                java.util.regex.Pattern.compile("-?\\d+(\\.\\d+)?([eE][+-]?\\d+)?");
        final Writer w;
        final String form, engine, head;
        final String[] names, kinds, types;
        long n;
        /** The first rows of a table say how wide its columns are. */
        List<String[]> first = new ArrayList<>();
        int[] wide;

        Out(Writer w, String form, String[] names, String[] kinds, String[] types, String into, String q, String engine)
                throws IOException {
            this.w = w;
            this.form = form;
            this.names = names;
            this.kinds = kinds;
            this.types = types;
            this.engine = engine;
            StringBuilder b = new StringBuilder("insert into ").append(into).append(" (");
            for (int i = 0; i < names.length; i++)
                b.append(i > 0 ? ", " : "").append(q).append(q.isEmpty() ? names[i] : names[i].replace(q, q + q)).append(q);
            head = b.append(") values (").toString();
            if (form.equals("csv") || form.equals("tsv")) line(names);
            else if (form.equals("json")) w.write("[");
        }

        void row(String[] v) throws IOException {
            n++;
            switch (form) {
                case "csv":
                case "tsv":
                    line(v);
                    break;
                case "json":
                    w.write(n > 1 ? ",\n  " : "\n  ");
                    object(v);
                    break;
                case "jsonl":
                    object(v);
                    w.write('\n');
                    break;
                case "insert":
                    w.write(head);
                    for (int i = 0; i < v.length; i++) {
                        if (i > 0) w.write(", ");
                        w.write(literal(v[i], kinds[i]));
                    }
                    w.write(");\n");
                    break;
                default:
                    if (first == null) cells(v, ' ');
                    else {
                        first.add(v);
                        if (first.size() >= 200) table();
                    }
            }
        }

        void end() throws IOException {
            if (form.equals("json")) w.write(n > 0 ? "\n]\n" : "]\n");
            else if ((form.equals("markdown") || form.equals("table")) && first != null) table();
        }

        private void table() throws IOException {
            List<String[]> all = first;
            first = null;
            wide = new int[names.length];
            for (int i = 0; i < names.length; i++) {
                wide[i] = Math.max(3, flat(names[i]).length());
                for (String[] v : all) wide[i] = Math.max(wide[i], flat(v[i]).length());
                wide[i] = Math.min(60, wide[i]);
            }
            cells(names, ' ');
            cells(null, '-');
            for (String[] v : all) cells(v, ' ');
        }

        private String flat(String v) {
            if (v == null) return form.equals("markdown") ? "" : "null";
            String one = v.replace("\r\n", "\n").replace('\r', '\n');
            return form.equals("markdown") ? one.replace("|", "\\|").replace("\n", "<br>") : one.replace('\n', ' ');
        }

        private void cells(String[] v, char fill) throws IOException {
            boolean md = form.equals("markdown");
            StringBuilder b = new StringBuilder(md ? "|" : "");
            for (int i = 0; i < names.length; i++) {
                boolean right = kinds[i].equals("number");
                String t = v == null ? "" : flat(v[i]);
                String pad = String.valueOf(fill).repeat(Math.max(0, wide[i] - t.length()));
                if (!md && i > 0) b.append(v == null ? "-+-" : " | ");
                if (md) b.append(' ');
                if (v == null && md && right) b.append(pad, 0, pad.length() - 1).append(':');
                else if (right) b.append(pad).append(t);
                else b.append(t).append(pad);
                if (md) b.append(" |");
            }
            w.write(b.toString().stripTrailing());
            w.write('\n');
        }

        private void line(String[] v) throws IOException {
            boolean csv = form.equals("csv");
            for (int i = 0; i < v.length; i++) {
                if (i > 0) w.write(csv ? ',' : '\t');
                String t = v[i];
                if (t == null) continue;
                boolean q = t.isEmpty() || t.indexOf('"') >= 0 || t.indexOf('\n') >= 0 || t.indexOf('\r') >= 0
                        || t.indexOf(csv ? ',' : '\t') >= 0
                        || Character.isWhitespace(t.charAt(0)) || Character.isWhitespace(t.charAt(t.length() - 1));
                w.write(q ? '"' + t.replace("\"", "\"\"") + '"' : t);
            }
            w.write('\n');
        }

        private void object(String[] v) throws IOException {
            w.write('{');
            for (int i = 0; i < v.length; i++) {
                if (i > 0) w.write(", ");
                w.write(str(names[i]));
                w.write(": ");
                String t = v[i];
                if (t != null && kinds[i].equals("number") && NUMBER.matcher(t).matches()) w.write(t);
                else if (t != null && kinds[i].equals("boolean") && t.matches("(?i)true|false|t|f|0|1"))
                    w.write(t.matches("(?i)t.*|1") ? "true" : "false");
                // The database checked it already.
                else if (t != null && types[i] != null && types[i].matches("(?i)jsonb?")) w.write(t.replace('\n', ' '));
                else w.write(str(t));
            }
            w.write('}');
        }

        private String literal(String v, String kind) {
            if (v == null) return "null";
            if ((kind.equals("number") || kind.equals("boolean")) && LOOSE.matcher(v).matches()) return v;
            if (kind.equals("boolean") && v.matches("(?i)true|false|t|f"))
                return v.matches("(?i)t.*") ? "true" : "false";
            if (kind.equals("bytes") && v.startsWith("0x")) {
                String x = v.substring(2);
                switch (engine) {
                    case "postgresql": return "'\\x" + x + "'";
                    case "sqlserver": return v;
                    case "oracle": return "hextoraw('" + x + "')";
                    default: return "X'" + x + "'";
                }
            }
            boolean slashes = engine.equals("mysql") || engine.equals("mariadb");
            String text = "'" + (slashes ? v.replace("\\", "\\\\") : v).replace("'", "''") + "'";
            if (kind.equals("time") && engine.equals("oracle") && v.matches("\\d{4}-\\d\\d-\\d\\d \\d.*"))
                return "timestamp " + text;
            return engine.equals("sqlserver") && kind.equals("text") ? "N" + text : text;
        }
    }

    private static void page(Conn c, StringBuilder b, int limit) throws Exception {
        ResultSet r = c.rows;
        int cols = r.getMetaData().getColumnCount(), n = 0;
        int[] types = new int[cols + 1];
        for (int i = 1; i <= cols; i++) types[i] = r.getMetaData().getColumnType(i);
        b.append("\"rows\":[");
        boolean more = true;
        // Wide rows end a page early, so that an answer stays small.
        while (n < limit && b.length() < 4_000_000) {
            if (!r.next()) {
                more = false;
                break;
            }
            b.append(n++ == 0 ? "[" : ",[");
            for (int i = 1; i <= cols; i++) {
                if (i > 1) b.append(',');
                cell(b, r, i, types[i], CELL);
            }
            b.append(']');
        }
        b.append("],\"more\":").append(more);
        c.came += n;
        // An open result of SQLite keeps the service from writing to the file.
        if (!more || c.sqlite) c.drop();
    }

    /** Text as the database writes it; numbers too, since a JSON number would lose digits. */
    private static void cell(StringBuilder b, ResultSet r, int i, int type, int most) throws Exception {
        String v;
        long whole = -1;
        switch (type) {
            case Types.BLOB:
            case Types.BINARY:
            case Types.VARBINARY:
            case Types.LONGVARBINARY: {
                byte[] head;
                try (InputStream in = r.getBinaryStream(i)) {
                    head = in == null ? null : in.readNBytes(65);
                }
                if (head == null) v = null;
                else {
                    StringBuilder x = new StringBuilder("0x");
                    for (int k = 0; k < Math.min(64, head.length); k++) x.append(String.format("%02x", head[k]));
                    v = x.toString();
                    // Not whole, however long it is.
                    if (head.length > 64) whole = v.length() + 1;
                }
                break;
            }
            case Types.CLOB:
            case Types.NCLOB: {
                Clob k = r.getClob(i);
                v = k == null ? null : k.getSubString(1, most);
                whole = k == null ? -1 : k.length();
                break;
            }
            case Types.DECIMAL:
            case Types.NUMERIC: {
                BigDecimal d = null;
                try {
                    d = r.getBigDecimal(i);
                    v = d == null ? null : d.toPlainString();
                } catch (SQLException | NumberFormatException e) {
                    v = r.getString(i);
                }
                break;
            }
            default:
                v = r.getString(i);
        }
        if (v == null) {
            b.append("null");
            return;
        }
        if (whole < 0) whole = v.length();
        if (v.length() > most) v = v.substring(0, most);
        if (whole > v.length()) b.append("{\"text\":").append(str(v)).append(",\"length\":").append(whole).append('}');
        else b.append(str(v));
    }

    private static String table(ResultSetMetaData m, int i) {
        try {
            return m.getTableName(i);
        } catch (SQLException e) {
            return "";
        }
    }

    private static String kind(int type) {
        switch (type) {
            case Types.TINYINT: case Types.SMALLINT: case Types.INTEGER: case Types.BIGINT: case Types.REAL:
            case Types.FLOAT: case Types.DOUBLE: case Types.DECIMAL: case Types.NUMERIC:
                return "number";
            case Types.DATE: case Types.TIME: case Types.TIMESTAMP: case Types.TIMESTAMP_WITH_TIMEZONE:
            case Types.TIME_WITH_TIMEZONE:
                return "time";
            case Types.BOOLEAN: case Types.BIT:
                return "boolean";
            case Types.BLOB: case Types.BINARY: case Types.VARBINARY: case Types.LONGVARBINARY:
                return "bytes";
            default:
                return "text";
        }
    }

    // ----------------------------------------------------------------- write

    /** All statements in one transaction: all of them count, or none. f[4]: how many rows each has to change, or -1. */
    /** Beside the connection that only reads; one that may write, for as long as this takes. */
    private static String writeFile(Conn c, String[] f) throws Exception {
        live(c);
        c.asked = f[3];
        long t = System.nanoTime();
        StringBuilder b = new StringBuilder("{\"changed\":[");
        Properties p = new Properties();
        p.putAll(c.given);
        p.setProperty("open_mode", "2");
        // Off in SQLite unless asked for, and then a row could lose the one it belongs to.
        p.setProperty("foreign_keys", "true");
        try (Connection s = c.driver.connect(c.url, p)) {
            s.setAutoCommit(false);
            try {
                run(c, s, f, Integer.parseInt(f[4]), b);
                s.commit();
            } catch (SQLException e) {
                s.rollback();
                throw e;
            }
        } finally {
            c.running = null;
        }
        return b.append("],\"ms\":").append(ms(t)).append('}').toString();
    }

    private static void run(Conn c, Connection s, String[] f, int want, StringBuilder b) throws SQLException {
        for (int i = 5; i < f.length; i++) {
            try (Statement st = s.createStatement()) {
                c.running = st;
                if (f[3].equals(c.stopped)) throw new SQLException("stopped", "57014");
                st.execute(f[i]);
                int n = Math.max(0, st.getUpdateCount());
                if (want >= 0 && n != want)
                    throw new SQLException("statement " + (i - 4) + " would change " + n + " rows; nothing was changed");
                b.append(i > 5 ? "," : "").append(n);
            }
        }
    }

    private static String write(Conn c, String[] f) throws Exception {
        c.drop();
        if (c.sqlite) return writeFile(c, f);
        c.asked = f[3];
        Connection s = live(c);
        int want = Integer.parseInt(f[4]);
        long t = System.nanoTime();
        StringBuilder b = new StringBuilder("{\"changed\":[");
        s.setReadOnly(false);
        s.setAutoCommit(true);
        if (c.mysql) tell(s, "set session transaction read write");
        s.setAutoCommit(false);
        try {
            if (c.postgres) tell(s, "set transaction read write");
            run(c, s, f, want, b);
            s.commit();
        } finally {
            c.running = null;
            s.rollback();
            if (c.mysql) {
                s.setAutoCommit(true);
                tell(s, "set session transaction read only");
                s.setAutoCommit(false);
            }
            reads(s);
        }
        return b.append("],\"ms\":").append(ms(t)).append('}').toString();
    }

    // ----------------------------------------------------------------- rest

    /** An open result holds a transaction in the database, a connection holds a place there. */
    private static void sweep() {
        while (true) {
            try {
                Thread.sleep(5_000);
            } catch (InterruptedException e) {
                return;
            }
            long now = System.currentTimeMillis();
            for (Conn c : CONNS.values()) {
                if (c.sql == null || now - c.used < CURSOR_MS || (c.rows == null && now - c.used < IDLE_MS)) continue;
                c.line.execute(() -> {
                    long idle = System.currentTimeMillis() - c.used;
                    if (idle >= CURSOR_MS) c.drop();
                    if (idle >= IDLE_MS) {
                        quiet(c.sql);
                        c.sql = null;
                    }
                });
            }
        }
    }

    private static void fail(String id, Throwable e, boolean stopped) {
        boolean big = e instanceof OutOfMemoryError || String.valueOf(e.getMessage()).contains("maxResultBuffer");
        String text = big ? "these rows are too big to show; ask for fewer columns" : e.getMessage() == null ? e.getClass().getSimpleName() : e.getMessage();
        Throwable why = e.getCause();
        if (why != null && why.getMessage() != null && !text.contains(why.getMessage())) text += ": " + why.getMessage();
        // Its own message is only the name.
        for (int n = 0; why != null && n < 9; why = why.getCause(), n++) {
            if (why instanceof java.net.UnknownHostException) {
                text += " (unknown host)";
                break;
            }
        }
        String state = e instanceof SQLException ? ((SQLException) e).getSQLState() : null;
        say(id, "{\"error\":" + str(text) + ",\"state\":" + str(state) + ",\"stopped\":" + stopped + "}");
    }

    private static synchronized void say(String id, String json) {
        try {
            byte[] b = ("{\"id\":" + id + ",\"answer\":" + json + "}").getBytes(StandardCharsets.UTF_8);
            out.writeInt(b.length);
            out.write(b);
            out.flush();
        } catch (IOException e) {
            System.exit(0);
        }
    }

    private static String ms(long since) {
        return String.format(Locale.ROOT, "%.1f", (System.nanoTime() - since) / 1e6);
    }

    private static String or(String s) {
        return s == null || s.isEmpty() ? null : s;
    }

    private static void quiet(AutoCloseable c) {
        try {
            if (c != null) c.close();
        } catch (Exception e) {
            // It was to be closed anyway.
        }
    }

    private static String str(String s) {
        if (s == null) return "null";
        StringBuilder b = new StringBuilder(s.length() + 2).append('"');
        for (int i = 0; i < s.length(); i++) {
            char ch = s.charAt(i);
            boolean lone = Character.isSurrogate(ch)
                    && !(Character.isHighSurrogate(ch) ? i + 1 < s.length() && Character.isLowSurrogate(s.charAt(i + 1))
                            : i > 0 && Character.isHighSurrogate(s.charAt(i - 1)));
            if (ch == '"' || ch == '\\') b.append('\\').append(ch);
            else if (ch == '\n') b.append("\\n");
            else if (ch == '\t') b.append("\\t");
            else if (ch < 0x20) b.append(String.format("\\u%04x", (int) ch));
            else b.append(lone ? '\uFFFD' : ch);
        }
        return b.append('"').toString();
    }
}
