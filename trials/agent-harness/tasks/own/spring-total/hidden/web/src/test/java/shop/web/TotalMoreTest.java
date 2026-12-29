package shop.web;

import static org.assertj.core.api.Assertions.assertThat;
import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.status;

import java.util.List;
import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.test.web.servlet.MockMvc;
import shop.orders.LoggingOrderEvents;
import shop.orders.NewOrder;
import shop.orders.OrderLine;
import shop.orders.OrderService;
import shop.orders.OrderStatus;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class TotalMoreTest {
    @Autowired
    MockMvc mvc;
    @Autowired
    OrderService service;
    @Autowired
    LoggingOrderEvents events;

    private void check(long unit, long cents, long discount) throws Exception {
        long id = service.create(new NewOrder("t", List.of(new OrderLine("A", 1, unit)))).id();
        mvc.perform(get("/orders/" + id + "/total")).andExpect(jsonPath("$.cents").value(cents))
                .andExpect(jsonPath("$.discountCents").value(discount));
        assertThat(events.sent().getLast().cents()).isEqualTo(unit);
    }

    @Test
    void theEdges() throws Exception {
        check(9999, 9999, 0);
        check(10000, 9500, 500);
        check(10019, 9519, 500);
        check(49999, 47500, 2499);
        check(50000, 45000, 5000);
    }

    @Test
    void cancelledCostsNothing() throws Exception {
        long id = service.create(new NewOrder("t", List.of(new OrderLine("A", 1, 60000)))).id();
        service.changeStatus(id, OrderStatus.CANCELLED);
        mvc.perform(get("/orders/" + id + "/total")).andExpect(jsonPath("$.cents").value(0)).andExpect(jsonPath("$.discountCents").value(0));
    }

    @Test
    void unknown() throws Exception {
        mvc.perform(get("/orders/88888/total")).andExpect(status().isNotFound()).andExpect(jsonPath("$.code").value("not_found"));
    }
}
