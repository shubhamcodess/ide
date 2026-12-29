package shop.web;

import org.springframework.stereotype.Component;
import shop.orders.NewOrder;
import shop.orders.Order;
import shop.orders.OrderLine;

@Component
public class OrderMapper {
    public NewOrder toDomain(OrderRequest request) {
        return new NewOrder(request.customer(),
                request.lines().stream().map(l -> new OrderLine(l.sku(), l.quantity(), l.unitCents())).toList());
    }

    public OrderResponse toResponse(Order order) {
        return new OrderResponse(order.id(), order.customer(), order.status().name(),
                order.lines().stream().map(l -> new OrderResponse.Line(l.sku(), l.quantity(), l.unitCents())).toList());
    }
}
