package demo.shop;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.function.Function;
import java.util.stream.Collectors;

/**
 * A small shop that uses much of the language.
 */
public class Shop {
    private static final int MAX = 0x10;
    public static final String NAME = "Shop $1";
    private static int counter = 0;

    // What is sold.
    private final List<Item> items = new ArrayList<>();
    private final Map<String, Integer> stock;
    private String owner;
    private boolean open;

    public Shop(Map<String, Integer> stock, String owner) {
        this.stock = stock;
        this.owner = owner;
        counter++;
    }

    public Shop() {
        this(new HashMap<>(), "nobody");
    }

    public String getOwner() {
        return owner;
    }

    public void setOwner(String owner) {
        this.owner = owner;
    }

    public boolean isOpen() {
        return open;
    }

    public void toggle() {
        open = !open;
    }

    /** Adds one. */
    public Shop add(Item item) {
        items.add(item);
        stock.put(item.getName(), stock.getOrDefault(item.getName(), 0) + 1);
        return this; // to go on
    }

    public Item find(String name) {
        for (Item i : items) {
            if (i.getName().equals(name)) {
                return i;
            }
        }
        return null;
    }

    public double total(double rate) {
        double sum = 0;
        for (int i = 0; i < items.size(); i++) {
            sum += items.get(i).price * rate;
        }
        return sum;
    }

    public static int counter() {
        return counter;
    }

    static int mix(int a, int b) {
        a = a << 2 | b & 3;
        return a ^ ~b >>> 1;
    }

    static String kind(Kind k) {
        switch (k) {
            case FOOD:
            case DRINK:
                return "eat";
            case TOOL:
                return "use";
            default:
                return "?";
        }
    }

    static int walk(int n) {
        int steps = 0;
        for (int i = n, j = 0; i > 1; i = i % 2 == 0 ? i / 2 : 3 * i + 1, j++) {
            if (i == 5) {
                continue;
            }
            steps += j;
        }
        return steps;
    }

    static String describe(Object o) {
        if (o instanceof String s && s.length() > 2) {
            return "text " + s.toUpperCase();
        } else if (o instanceof Integer) {
            return "number " + (((Integer) o) + 1);
        }
        return o == null ? "nothing" : o.toString();
    }

    static String loops() {
        StringBuilder sb = new StringBuilder();
        for (int i = 10; i > 0; i -= 3) sb.append(i).append(',');
        for (int i = 0; i <= 2; i++) {
            for (char c = 'a'; c < 'd'; c++) {
                if (c == 'b') continue;
                sb.append(c);
            }
        }
        int x = 0;
        outer:
        while (true) {
            do {
                x++;
                if (x > 5) break outer;
            } while (x < 100);
        }
        int[] numbers = {3, 1, 2};
        int[][] grid = new int[2][3];
        grid[1][2] = numbers[0];
        long big = 5;
        int a, b;
        a = b = 7;
        sb.append(x).append(numbers.length).append(grid[1][2]).append(big).append(a + b);
        return sb.toString();
    }

    static String risky(String text) {
        try {
            int v = Integer.parseInt(text);
            return "ok" + v;
        } catch (NumberFormatException | NullPointerException e) {
            return "bad";
        } finally {
            counter += 10;
        }
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof Shop)) return false;
        Shop other = (Shop) o;
        return open == other.open && Objects.equals(owner, other.owner);
    }

    @Override
    public int hashCode() {
        return Objects.hash(owner, open);
    }

    public enum Kind {
        FOOD("f"), DRINK("d") {
            @Override
            String label() {
                return "wet";
            }
        },
        TOOL("t"); // last

        private final String code;

        Kind(String code) {
            this.code = code;
        }

        String label() {
            return code + ordinal();
        }
    }

    public interface Priced {
        double price();

        default String shown() {
            return String.format("%.2f", price());
        }
    }

    public record Point(int x, int y) {
        static Point origin() {
            return new Point(0, 0);
        }

        int sum() {
            return x + y;
        }
    }

    public static class Item implements Priced {
        private final String name;
        final double price;
        private final Kind kind;

        public Item(String name, double price, Kind kind) {
            this.name = name;
            this.price = price;
            this.kind = kind;
        }

        public String getName() {
            return name;
        }

        public Kind getKind() {
            return kind;
        }

        @Override
        public double price() {
            return price;
        }
    }

    public static abstract class Base {
        protected int level;

        protected Base(int level) {
            this.level = level;
        }

        abstract String go();

        public String twice() {
            return go() + go();
        }
    }

    public static class Derived extends Base {
        public Derived() {
            super(3);
        }

        @Override
        String go() {
            return "L" + level;
        }
    }

    public static void main(String[] args) {
        Shop shop = new Shop();
        shop.add(new Item("bread", 2.5, Kind.FOOD))
            .add(new Item("tea", 4, Kind.DRINK))
            .add(new Item("saw", 12, Kind.TOOL));
        shop.setOwner("Ada");
        shop.toggle();
        System.out.println(shop.getOwner() + " " + shop.isOpen() + " " + shop.total(2) + " " + NAME + MAX);
        System.out.println(shop.find("tea").getKind().label() + shop.find("saw").getKind().label());
        System.out.println(shop.find("none") == null);
        System.out.println(shop.find("tea").shown());
        System.out.println(mix(5, 6) + " " + kind(Kind.DRINK) + kind(Kind.TOOL) + " " + walk(7));
        System.out.println(describe("abc") + describe(4) + describe(null) + describe("x"));
        System.out.println(loops());
        System.out.println(risky("12") + risky("x") + counter());
        System.out.println(new Shop().equals(new Shop()) + " " + shop.equals(null));
        System.out.println(new Point(1, 2).sum() + Point.origin().x() + " " + new Point(3, 4).y());
        System.out.println(new Derived().twice());
        List<String> names = shop.items.stream()
            .filter(i -> i.price > 3)
            .map(Item::getName)
            .sorted(Comparator.reverseOrder())
            .collect(Collectors.toList());
        System.out.println(names);
        Function<Integer, Integer> twice = n -> {
            if (n < 0) {
                return 0;
            }
            return n * 2;
        };
        System.out.println(twice.apply(4) + twice.apply(-1));
        Runnable r = () -> System.out.println("ran");
        r.run();
        Priced p = new Priced() {
            @Override
            public double price() {
                return 1;
            }
        };
        System.out.println(p.shown());
        for (Map.Entry<String, Integer> e : shop.stock.entrySet()) {
            if (e.getKey().startsWith("b")) {
                System.out.println(e.getKey() + "=" + e.getValue());
            }
        }
        int day = 3;
        String part = switch (day) {
            case 1, 7 -> "end";
            case 3 -> {
                String t = "mid";
                yield t + "week";
            }
            default -> "week";
        };
        System.out.println(part);
        String block = """
            Dear $you,
              "hello"
            """;
        System.out.print(block);
        int i = 0;
        int j = i++ + ++i;
        System.out.println(i + j + "!" + i + j);
        char c = 'a';
        c += 1;
        System.out.println((int) c + (char) (c + 1) + "" + (long) 3.7);
    }
}
