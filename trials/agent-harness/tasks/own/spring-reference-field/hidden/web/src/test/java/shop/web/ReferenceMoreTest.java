package shop.web;

import static org.assertj.core.api.Assertions.assertThat;
import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;

import java.util.List;
import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.test.web.servlet.MockMvc;
import shop.orders.LoggingOrderEvents;
import shop.orders.NewOrder;
import shop.orders.Order;
import shop.orders.OrderLine;
import shop.orders.OrderService;
import shop.orders.OrderStatus;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class ReferenceMoreTest {
    @Autowired
    MockMvc mvc;
    @Autowired
    OrderService service;
    @Autowired
    LoggingOrderEvents events;
    private final List<OrderLine> lines = List.of(new OrderLine("A", 1, 1));

    @Test
    void keptWhenTheStatusChanges() {
        Order order = service.create(new NewOrder("m", lines, "K-1"));
        assertThat(service.changeStatus(order.id(), OrderStatus.SHIPPED).reference()).isEqualTo("K-1");
        assertThat(events.sent().getLast().reference()).isEqualTo("K-1");
    }

    @Test
    void blankIsNone() {
        assertThat(service.create(new NewOrder("m", lines, "  ")).reference()).isNull();
        assertThat(service.create(new NewOrder("m", lines)).reference()).isNull();
        assertThat(events.sent().getLast().reference()).isNull();
    }

    @Test
    void togetherWithOtherFilters() throws Exception {
        service.create(new NewOrder("one", lines, "SAME"));
        service.create(new NewOrder("two", lines, "SAME"));
        service.create(new NewOrder("two", lines, "same"));
        mvc.perform(get("/orders").param("reference", "SAME")).andExpect(jsonPath("$.total").value(2));
        mvc.perform(get("/orders").param("reference", "SAME").param("customer", "two")).andExpect(jsonPath("$.total").value(1))
                .andExpect(jsonPath("$.items.length()").value(1));
    }
}
