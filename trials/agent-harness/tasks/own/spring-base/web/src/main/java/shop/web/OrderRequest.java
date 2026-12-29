package shop.web;

import java.util.List;

public record OrderRequest(String customer, List<Line> lines) {
    public record Line(String sku, int quantity, long unitCents) {
    }
}
