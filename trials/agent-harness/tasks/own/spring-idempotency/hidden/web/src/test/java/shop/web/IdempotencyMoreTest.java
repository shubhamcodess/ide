package shop.web;

import static org.assertj.core.api.Assertions.assertThat;
import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.post;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.status;

import com.fasterxml.jackson.databind.ObjectMapper;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.http.MediaType;
import org.springframework.test.web.servlet.MockMvc;
import org.springframework.test.web.servlet.request.MockHttpServletRequestBuilder;
import shop.orders.LoggingOrderEvents;
import shop.orders.OrderRepository;
import shop.orders.OrderService;
import shop.orders.OrderStatus;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class IdempotencyMoreTest {
    @Autowired
    MockMvc mvc;
    @Autowired
    OrderService service;
    @Autowired
    OrderRepository repository;
    @Autowired
    LoggingOrderEvents events;

    private MockHttpServletRequestBuilder order(String customer) {
        return post("/orders").contentType(MediaType.APPLICATION_JSON)
                .content("{\"customer\":\"" + customer + "\",\"lines\":[{\"sku\":\"A\",\"quantity\":1,\"unitCents\":1}]}");
    }

    @Test
    void theOrderAsItIsNowAndNoNewEvent() throws Exception {
        String body = mvc.perform(order("now").header("Idempotency-Key", "n1")).andReturn().getResponse().getContentAsString();
        service.changeStatus(new ObjectMapper().readTree(body).get("id").asLong(), OrderStatus.SHIPPED);
        int sent = events.sent().size();
        mvc.perform(order("now").header("Idempotency-Key", "n1")).andExpect(status().isOk()).andExpect(jsonPath("$.status").value("SHIPPED"));
        assertThat(events.sent()).hasSize(sent);
    }

    @Test
    void withoutAKeyAsBefore() throws Exception {
        mvc.perform(order("free")).andExpect(status().isCreated());
        mvc.perform(order("free").header("Idempotency-Key", " ")).andExpect(status().isCreated());
        mvc.perform(order("free").header("Idempotency-Key", " ")).andExpect(status().isCreated());
        assertThat(repository.count("free", null)).isEqualTo(3);
    }

    @Test
    void atTheSameTime() throws Exception {
        var pool = Executors.newFixedThreadPool(8);
        var start = new CountDownLatch(1);
        for (int i = 0; i < 40; i++) {
            pool.submit(() -> {
                start.await();
                return mvc.perform(order("race").header("Idempotency-Key", "r1")).andReturn();
            });
        }
        start.countDown();
        pool.shutdown();
        assertThat(pool.awaitTermination(20, TimeUnit.SECONDS)).isTrue();
        assertThat(repository.count("race", null)).isEqualTo(1);
    }
}
