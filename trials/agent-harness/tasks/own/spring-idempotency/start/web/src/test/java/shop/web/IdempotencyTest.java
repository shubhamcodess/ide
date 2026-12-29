package shop.web;

import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;
import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.post;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.status;

import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.http.MediaType;
import org.springframework.test.web.servlet.MockMvc;
import org.springframework.test.web.servlet.request.MockHttpServletRequestBuilder;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class IdempotencyTest {
    @Autowired
    MockMvc mvc;

    private MockHttpServletRequestBuilder order(String customer) {
        return post("/orders").contentType(MediaType.APPLICATION_JSON)
                .content("{\"customer\":\"" + customer + "\",\"lines\":[{\"sku\":\"A\",\"quantity\":1,\"unitCents\":1}]}");
    }

    @Test
    void sentTwiceStoredOnce() throws Exception {
        mvc.perform(order("twice").header("Idempotency-Key", "k1")).andExpect(status().isCreated());
        mvc.perform(order("twice").header("Idempotency-Key", "k1")).andExpect(status().isOk()).andExpect(jsonPath("$.customer").value("twice"));
        mvc.perform(get("/orders").param("customer", "twice")).andExpect(jsonPath("$.total").value(1));
    }

    @Test
    void anotherBodyIsAConflict() throws Exception {
        mvc.perform(order("a").header("Idempotency-Key", "k2")).andExpect(status().isCreated());
        mvc.perform(order("b").header("Idempotency-Key", "k2")).andExpect(status().isConflict()).andExpect(jsonPath("$.code").value("key_reused"));
    }
}
