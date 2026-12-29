package shop.web;

import java.util.List;

public record OrderResponse(long id, String customer, String status, List<Line> lines) {
    public record Line(String sku, int quantity, long unitCents) {
    }
}
