package shop.common;

import java.util.concurrent.atomic.AtomicLong;

public class Ids {
    private final AtomicLong last = new AtomicLong();

    public long next() {
        return last.incrementAndGet();
    }
}
