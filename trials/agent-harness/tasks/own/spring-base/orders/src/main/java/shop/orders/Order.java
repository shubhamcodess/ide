package shop.orders;

import java.util.List;

public record Order(long id, String customer, List<OrderLine> lines, OrderStatus status) {
    public Order withStatus(OrderStatus next) {
        return new Order(id, customer, lines, next);
    }
}
