package shop.web;

import static org.assertj.core.api.Assertions.assertThat;
import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.post;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.status;

import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.http.MediaType;
import org.springframework.test.web.servlet.MockMvc;
import shop.orders.LoggingOrderEvents;
import shop.orders.OrderRepository;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class ValidationMoreTest {
    @Autowired
    MockMvc mvc;
    @Autowired
    OrderRepository repository;
    @Autowired
    LoggingOrderEvents events;

    private void refused(String body, String message) throws Exception {
        long rows = repository.count(null, null);
        int sent = events.sent().size();
        mvc.perform(post("/orders").contentType(MediaType.APPLICATION_JSON).content(body))
                .andExpect(status().isBadRequest())
                .andExpect(jsonPath("$.code").value("invalid")).andExpect(jsonPath("$.message").value(message));
        assertThat(repository.count(null, null)).isEqualTo(rows);
        assertThat(events.sent()).hasSize(sent);
    }

    @Test
    void missing() throws Exception {
        refused("{}", "customer is needed");
        refused("{\"customer\":\"c\"}", "lines are needed");
        refused("{\"customer\":\"c\",\"lines\":[]}", "lines are needed");
    }

    @Test
    void linesAreCounted() throws Exception {
        String good = "{\"sku\":\"A\",\"quantity\":999,\"unitCents\":0}";
        refused("{\"customer\":\"c\",\"lines\":[" + good + ",{\"quantity\":1,\"unitCents\":1}]}", "line 2: sku is needed");
        refused("{\"customer\":\"c\",\"lines\":[" + good + ",{\"sku\":\"B\",\"quantity\":1000,\"unitCents\":-1}]}", "line 2: quantity must be from 1 to 999");
        refused("{\"customer\":\"c\",\"lines\":[{\"sku\":\"B\",\"quantity\":1,\"unitCents\":-1},{\"quantity\":0}]}", "line 1: unitCents must not be negative");
    }

    @Test
    void broken() throws Exception {
        refused("{\"customer\":", "body cannot be read");
    }

    @Test
    void goodOnesPass() throws Exception {
        mvc.perform(post("/orders").contentType(MediaType.APPLICATION_JSON)
                .content("{\"customer\":\"c\",\"lines\":[{\"sku\":\"A\",\"quantity\":999,\"unitCents\":0}]}")).andExpect(status().isCreated());
    }
}
