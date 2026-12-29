package shop.orders;

import java.util.List;

public record NewOrder(String customer, List<OrderLine> lines) {
}
