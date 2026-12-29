package shop.web;

import static org.assertj.core.api.Assertions.assertThat;
import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.status;

import java.util.ArrayList;
import java.util.List;
import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.test.web.servlet.MockMvc;
import shop.orders.NewOrder;
import shop.orders.OrderLine;
import shop.orders.OrderService;
import shop.orders.OrderStatus;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class ListMoreTest {
    @Autowired
    MockMvc mvc;
    @Autowired
    OrderService service;

    @Test
    void everyOrderOnceAndInOrder() {
        List<Long> made = new ArrayList<>();
        for (int i = 0; i < 25; i++) made.add(service.create(new NewOrder("many", List.of(new OrderLine("A", 1, 1)))).id());
        List<Long> seen = new ArrayList<>();
        for (int page = 0; page < 4; page++) service.list("many", null, page, 7).items().forEach(o -> seen.add(o.id()));
        assertThat(seen).isEqualTo(made);
    }

    @Test
    void bothFiltersCount() throws Exception {
        long id = service.create(new NewOrder("both", List.of(new OrderLine("A", 1, 1)))).id();
        service.create(new NewOrder("both", List.of(new OrderLine("A", 1, 1))));
        service.changeStatus(id, OrderStatus.SHIPPED);
        mvc.perform(get("/orders").param("customer", "both").param("status", "SHIPPED")).andExpect(jsonPath("$.total").value(1));
    }

    @Test
    void sizes() throws Exception {
        for (String size : List.of("0", "-5", "101")) {
            mvc.perform(get("/orders").param("size", size)).andExpect(status().isBadRequest()).andExpect(jsonPath("$.code").value("invalid"));
        }
        mvc.perform(get("/orders").param("size", "100")).andExpect(status().isOk());
    }
}
