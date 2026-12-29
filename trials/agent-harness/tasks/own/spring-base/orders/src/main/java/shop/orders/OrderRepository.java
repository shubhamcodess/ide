package shop.orders;

import java.util.List;
import java.util.Optional;

public interface OrderRepository {
    Order save(Order order);

    Optional<Order> byId(long id);

    /** Orders by id. A null filter fits everything. */
    List<Order> find(String customer, OrderStatus status, int offset, int limit);

    long count(String customer, OrderStatus status);
}
