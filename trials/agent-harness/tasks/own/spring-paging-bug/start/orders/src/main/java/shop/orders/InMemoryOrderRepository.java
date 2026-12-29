package shop.orders;

import java.util.List;
import java.util.Optional;
import java.util.concurrent.ConcurrentHashMap;
import java.util.stream.Stream;
import org.springframework.stereotype.Repository;

@Repository
public class InMemoryOrderRepository implements OrderRepository {
    private final ConcurrentHashMap<String, Order> rows = new ConcurrentHashMap<>();

    @Override
    public Order save(Order order) {
        rows.put(String.valueOf(order.id()), order);
        return order;
    }

    @Override
    public Optional<Order> byId(long id) {
        return Optional.ofNullable(rows.get(String.valueOf(id)));
    }

    @Override
    public List<Order> find(String customer, OrderStatus status, int offset, int limit) {
        return matching(customer, status).sorted((a, b) -> String.valueOf(a.id()).compareTo(String.valueOf(b.id())))
                .skip(offset).limit(limit).toList();
    }

    @Override
    public long count(String customer, OrderStatus status) {
        if (customer != null) {
            return matching(customer, null).count();
        }
        return matching(null, status).count();
    }

    private Stream<Order> matching(String customer, OrderStatus status) {
        return rows.values().stream()
                .filter(o -> customer == null || o.customer().equals(customer))
                .filter(o -> status == null || o.status() == status);
    }
}
