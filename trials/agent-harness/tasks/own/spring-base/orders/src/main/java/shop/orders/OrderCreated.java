package shop.orders;

public record OrderCreated(long orderId, String customer, long cents) {
}
