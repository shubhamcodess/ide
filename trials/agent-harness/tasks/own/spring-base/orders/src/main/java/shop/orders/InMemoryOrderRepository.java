package shop.orders;

import java.util.List;
import java.util.Optional;
import java.util.concurrent.ConcurrentSkipListMap;
import java.util.stream.Stream;
import org.springframework.stereotype.Repository;

@Repository
public class InMemoryOrderRepository implements OrderRepository {
    private final ConcurrentSkipListMap<Long, Order> rows = new ConcurrentSkipListMap<>();

    @Override
    public Order save(Order order) {
        rows.put(order.id(), order);
        return order;
    }

    @Override
    public Optional<Order> byId(long id) {
        return Optional.ofNullable(rows.get(id));
    }

    @Override
    public List<Order> find(String customer, OrderStatus status, int offset, int limit) {
        return matching(customer, status).skip(offset).limit(limit).toList();
    }

    @Override
    public long count(String customer, OrderStatus status) {
        return matching(customer, status).count();
    }

    private Stream<Order> matching(String customer, OrderStatus status) {
        return rows.values().stream()
                .filter(o -> customer == null || o.customer().equals(customer))
                .filter(o -> status == null || o.status() == status);
    }
}
