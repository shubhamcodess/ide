package shop.orders;

/** Tells other services about an order. */
public interface OrderEvents {
    void created(OrderCreated event);
}
