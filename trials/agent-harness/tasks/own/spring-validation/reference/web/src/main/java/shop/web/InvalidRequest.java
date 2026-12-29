package shop.web;

class InvalidRequest extends RuntimeException {
    InvalidRequest(String message) {
        super(message);
    }

    static void check(OrderRequest r) {
        if (r.customer() == null || r.customer().isBlank()) throw new InvalidRequest("customer is needed");
        if (r.lines() == null || r.lines().isEmpty()) throw new InvalidRequest("lines are needed");
        int n = 0;
        for (var line : r.lines()) {
            n++;
            if (line.sku() == null || line.sku().isBlank()) throw new InvalidRequest("line " + n + ": sku is needed");
            if (line.quantity() < 1 || line.quantity() > 999) throw new InvalidRequest("line " + n + ": quantity must be from 1 to 999");
            if (line.unitCents() < 0) throw new InvalidRequest("line " + n + ": unitCents must not be negative");
        }
    }
}
