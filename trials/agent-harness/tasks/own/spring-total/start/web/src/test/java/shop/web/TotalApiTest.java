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
class TotalApiTest {
    @Autowired
    MockMvc mvc;
    @Autowired
    OrderService service;

    @Test
    void withoutADiscount() throws Exception {
        long id = service.create(new NewOrder("t", List.of(new OrderLine("A", 3, 1000)))).id();
        mvc.perform(get("/orders/" + id + "/total")).andExpect(status().isOk())
                .andExpect(jsonPath("$.orderId").value(id))
                .andExpect(jsonPath("$.cents").value(3000)).andExpect(jsonPath("$.discountCents").value(0));
    }

    @Test
    void fivePercent() throws Exception {
        long id = service.create(new NewOrder("t", List.of(new OrderLine("A", 1, 12000)))).id();
        mvc.perform(get("/orders/" + id + "/total")).andExpect(jsonPath("$.cents").value(11400));
    }
}
