package shop.orders;

public record OrderTotal(long orderId, long cents, long discountCents) {
}
