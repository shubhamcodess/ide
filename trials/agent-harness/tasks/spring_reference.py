"""Solutions of our own for the Spring tasks, to show that the hidden tests can be passed: python3 spring_reference.py <task> <folder>"""
import re
import sys
from pathlib import Path

O, W = "orders/src/main/java/shop/orders/", "web/src/main/java/shop/web/"
HANDLER = '''    @ExceptionHandler
    @ResponseStatus(HttpStatus.BAD_REQUEST)
    public ApiError invalid(%s e) {
        return new ApiError("invalid", %s);
    }

'''
CHANGES = {
    "spring-total": [
        (O + "OrderService.java", "    public PageResult<Order> list", '''    public OrderTotal total(long id) {
        Order order = get(id);
        if (order.status() == OrderStatus.CANCELLED) {
            return new OrderTotal(id, 0, 0);
        }
        long sum = prices.total(order.lines());
        long discount = sum * (sum >= 50_000 ? 10 : sum >= 10_000 ? 5 : 0) / 100;
        return new OrderTotal(id, sum - discount, discount);
    }

    public PageResult<Order> list'''),
        (W + "OrderController.java", "    @GetMapping\n", '''    @GetMapping("/{id}/total")
    public shop.orders.OrderTotal total(@PathVariable("id") long id) {
        return service.total(id);
    }

    @GetMapping
''')],
    "spring-validation": [
        (W + "OrderController.java", "        return mapper.toResponse(service.create(", "        InvalidRequest.check(request);\n        return mapper.toResponse(service.create("),
        (W + "ErrorHandler.java", "    @ExceptionHandler\n", HANDLER % ("InvalidRequest", "e.getMessage()")
         + (HANDLER % ("org.springframework.http.converter.HttpMessageNotReadableException", '"body cannot be read"')).replace("invalid(", "unreadable(")
         + "    @ExceptionHandler\n")],
    "spring-paging-bug": [
        (O + "OrderService.java", "repository.find(customer, status, page, size)", "repository.find(customer, status, page * size, size)"),
        (O + "OrderService.java", "        return new PageResult<>(", '''        if (page < 0 || size < 1 || size > 100) {
            throw new IllegalArgumentException("page or size is out of range");
        }
        return new PageResult<>('''),
        (O + "InMemoryOrderRepository.java", "String.valueOf(a.id()).compareTo(String.valueOf(b.id()))", "Long.compare(a.id(), b.id())"),
        (O + "InMemoryOrderRepository.java", '''        if (customer != null) {
            return matching(customer, null).count();
        }
        return matching(null, status)''', "        return matching(customer, status)"),
        (W + "ErrorHandler.java", "    @ExceptionHandler\n", HANDLER % ("IllegalArgumentException", "e.getMessage()") + "    @ExceptionHandler\n")],
    "spring-reference-field": [
        (O + "Order.java", "OrderStatus status) {", "OrderStatus status, String reference) {"), (O + "Order.java", "lines, next)", "lines, next, reference)"),
        (O + "NewOrder.java", "List<OrderLine> lines) {\n", '''List<OrderLine> lines, String reference) {
    public NewOrder {
        reference = reference == null || reference.isBlank() ? null : reference.trim();
    }

    public NewOrder(String customer, List<OrderLine> lines) {
        this(customer, lines, null);
    }
'''),
        (O + "OrderCreated.java", "long cents)", "long cents, String reference)"),
        (O + "OrderRepository.java", "OrderStatus status", "OrderStatus status, String reference"),
        (O + "InMemoryOrderRepository.java", "OrderStatus status", "OrderStatus status, String reference"),
        (O + "InMemoryOrderRepository.java", "matching(customer, status)", "matching(customer, status, reference)"),
        (O + "InMemoryOrderRepository.java", "o.status() == status);", "o.status() == status)\n                .filter(o -> reference == null || reference.equals(o.reference()));"),
        (O + "OrderService.java", "OrderStatus.OPEN)", "OrderStatus.OPEN, request.reference())"),
        (O + "OrderService.java", "prices.total(order.lines()))", "prices.total(order.lines()), order.reference())"),
        (O + "OrderService.java", "OrderStatus status, int", "OrderStatus status, String reference, int"),
        (O + "OrderService.java", "(customer, status", "(customer, status, reference"),
        (W + "OrderRequest.java", "List<Line> lines)", "List<Line> lines, String reference)"), (W + "OrderResponse.java", "List<Line> lines)", "List<Line> lines, String reference)"),
        (W + "OrderMapper.java", "l.unitCents())).toList());\n    }\n\n", "l.unitCents())).toList(), request.reference());\n    }\n\n"),
        (W + "OrderMapper.java", "OrderResponse.Line(l.sku(), l.quantity(), l.unitCents())).toList());", "OrderResponse.Line(l.sku(), l.quantity(), l.unitCents())).toList(), order.reference());"),
        (W + "OrderController.java", '''OrderStatus status,
''', '''OrderStatus status,
                                          @RequestParam(name = "reference", required = false) String reference,
'''),
        (W + "OrderController.java", "list(customer, status,", "list(customer, status, reference,")],
    "spring-idempotency": [
        (W + "OrderController.java", '''    @PostMapping
    @ResponseStatus(HttpStatus.CREATED)
    public OrderResponse create(@RequestBody OrderRequest request) {
        return mapper.toResponse(service.create(mapper.toDomain(request)));
    }''', '''    private record Made(OrderRequest request, long id) {
    }

    private final java.util.Map<String, Made> made = new java.util.concurrent.ConcurrentHashMap<>();

    @PostMapping
    public org.springframework.http.ResponseEntity<Object> create(@RequestBody OrderRequest request,
            @org.springframework.web.bind.annotation.RequestHeader(name = "Idempotency-Key", required = false) String key) {
        if (key == null || key.isBlank()) {
            return org.springframework.http.ResponseEntity.status(201).body(mapper.toResponse(service.create(mapper.toDomain(request))));
        }
        boolean[] fresh = {false};
        Made one = made.computeIfAbsent(key, k -> {
            fresh[0] = true;
            return new Made(request, service.create(mapper.toDomain(request)).id());
        });
        if (!one.request().equals(request)) {
            return org.springframework.http.ResponseEntity.status(409).body(new shop.common.ApiError("key_reused", "the key belongs to another order"));
        }
        return org.springframework.http.ResponseEntity.status(fresh[0] ? 201 : 200).body(mapper.toResponse(service.get(one.id())));
    }''')],
}


def apply(task, folder):
    for name, old, new in CHANGES[task]:
        file = Path(folder) / name
        text = file.read_text()
        if old not in text:
            raise SystemExit(f"{task}: {name} has no {old[:50]!r}")
        file.write_text(text.replace(old, new, 1) if old.startswith("    @") else text.replace(old, new))


if __name__ == "__main__":
    apply(*sys.argv[1:])
