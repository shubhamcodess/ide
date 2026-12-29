package shop.web;

import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.status;

import java.util.List;
import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.test.web.servlet.MockMvc;
import shop.orders.NewOrder;
import shop.orders.OrderLine;
import shop.orders.OrderService;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class ListTest {
    @Autowired
    MockMvc mvc;
    @Autowired
    OrderService service;

    @Test
    void theSecondPageGoesOn() throws Exception {
        long first = service.create(new NewOrder("list", List.of(new OrderLine("A", 1, 1)))).id();
        for (int i = 0; i < 3; i++) service.create(new NewOrder("list", List.of(new OrderLine("A", 1, 1))));
        mvc.perform(get("/orders").param("customer", "list").param("page", "1").param("size", "2"))
                .andExpect(jsonPath("$.items[0].id").value(first + 2)).andExpect(jsonPath("$.total").value(4));
    }

    @Test
    void aBadPageIsRefused() throws Exception {
        mvc.perform(get("/orders").param("page", "-1")).andExpect(status().isBadRequest()).andExpect(jsonPath("$.code").value("invalid"));
    }
}
