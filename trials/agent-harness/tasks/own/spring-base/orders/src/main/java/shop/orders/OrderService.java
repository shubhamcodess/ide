package shop.orders;

import org.springframework.stereotype.Service;
import shop.common.Ids;
import shop.common.NotFoundException;
import shop.common.PageResult;

@Service
public class OrderService {
    private final OrderRepository repository;
    private final PriceCalculator prices;
    private final OrderEvents events;
    private final Ids ids = new Ids();

    public OrderService(OrderRepository repository, PriceCalculator prices, OrderEvents events) {
        this.repository = repository;
        this.prices = prices;
        this.events = events;
    }

    public Order create(NewOrder request) {
        Order order = repository.save(new Order(ids.next(), request.customer(), request.lines(), OrderStatus.OPEN));
        events.created(new OrderCreated(order.id(), order.customer(), prices.total(order.lines())));
        return order;
    }

    public Order get(long id) {
        return repository.byId(id).orElseThrow(() -> new NotFoundException("Order", id));
    }

    public PageResult<Order> list(String customer, OrderStatus status, int page, int size) {
        return new PageResult<>(repository.find(customer, status, page * size, size), page, size, repository.count(customer, status));
    }

    public Order changeStatus(long id, OrderStatus next) {
        return repository.save(get(id).withStatus(next));
    }
}
