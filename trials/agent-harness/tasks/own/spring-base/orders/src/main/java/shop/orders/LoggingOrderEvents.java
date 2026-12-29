package shop.orders;

import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import org.springframework.stereotype.Component;

/** Keeps the events in memory; the real one writes to Kafka. */
@Component
public class LoggingOrderEvents implements OrderEvents {
    private final List<OrderCreated> sent = new CopyOnWriteArrayList<>();

    @Override
    public void created(OrderCreated event) {
        sent.add(event);
    }

    public List<OrderCreated> sent() {
        return List.copyOf(sent);
    }
}
