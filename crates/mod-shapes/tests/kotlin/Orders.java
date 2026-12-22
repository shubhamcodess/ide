package demo.orders;

import java.time.Duration;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import lombok.Data;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RestController;

/** Orders over HTTP. */
@Slf4j
@RestController
@RequiredArgsConstructor
@RequestMapping(value = "/orders", produces = "application/json")
public class Orders {
    // Where they are kept.
    private final Store store;

    @Autowired
    private Clock clock;

    @Value("${orders.limit:10}")
    private int limit;

    @GetMapping("/{id}")
    public ResponseEntity<Order> one(@PathVariable String id) {
        Order order = store.find(id);
        if (order == null) {
            log.warn("no order {}", id);
            return ResponseEntity.notFound().build();
        }
        order.setNote("seen by " + clock.zone());
        return ResponseEntity.ok(order);
    }

    @GetMapping
    public Map<String, Object> all() {
        List<Order> found = store.all();
        return Map.of("count", found.size(), "limit", limit, "orders", found);
    }

    void pause(int seconds) throws InterruptedException {
        Thread.sleep(Duration.ofSeconds(seconds).toMillis());
    }

    Optional<String> note(Order order) {
        return Optional.ofNullable(order.getNote()).filter(n -> !n.isEmpty());
    }

    @Data
    public static class Order {
        private final String id;
        private String note = "none";
        private boolean paid;
    }

    public interface Store {
        Order find(String id);

        List<Order> all();
    }

    public interface Clock {
        String zone();
    }
}
