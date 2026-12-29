package shop.web;

import org.springframework.http.HttpStatus;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.ResponseStatus;
import org.springframework.web.bind.annotation.RestController;
import shop.common.PageResult;
import shop.orders.Order;
import shop.orders.OrderService;
import shop.orders.OrderStatus;

@RestController
@RequestMapping("/orders")
public class OrderController {
    private final OrderService service;
    private final OrderMapper mapper;

    public OrderController(OrderService service, OrderMapper mapper) {
        this.service = service;
        this.mapper = mapper;
    }

    @PostMapping
    @ResponseStatus(HttpStatus.CREATED)
    public OrderResponse create(@RequestBody OrderRequest request) {
        return mapper.toResponse(service.create(mapper.toDomain(request)));
    }

    @GetMapping("/{id}")
    public OrderResponse get(@PathVariable("id") long id) {
        return mapper.toResponse(service.get(id));
    }

    @GetMapping
    public PageResult<OrderResponse> list(@RequestParam(name = "customer", required = false) String customer,
                                          @RequestParam(name = "status", required = false) OrderStatus status,
                                          @RequestParam(name = "page", defaultValue = "0") int page,
                                          @RequestParam(name = "size", defaultValue = "20") int size) {
        PageResult<Order> found = service.list(customer, status, page, size);
        return new PageResult<>(found.items().stream().map(mapper::toResponse).toList(), found.page(), found.size(), found.total());
    }
}
