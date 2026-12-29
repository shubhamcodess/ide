package shop.web;

import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.post;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.status;

import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.http.MediaType;
import org.springframework.test.web.servlet.MockMvc;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class ValidationTest {
    @Autowired
    MockMvc mvc;

    private void refused(String body, String message) throws Exception {
        mvc.perform(post("/orders").contentType(MediaType.APPLICATION_JSON).content(body))
                .andExpect(status().isBadRequest())
                .andExpect(jsonPath("$.code").value("invalid")).andExpect(jsonPath("$.message").value(message));
    }

    @Test
    void customer() throws Exception {
        refused("{\"customer\":\" \",\"lines\":[{\"sku\":\"A\",\"quantity\":1,\"unitCents\":1}]}", "customer is needed");
    }

    @Test
    void quantity() throws Exception {
        refused("{\"customer\":\"c\",\"lines\":[{\"sku\":\"A\",\"quantity\":0,\"unitCents\":1}]}", "line 1: quantity must be from 1 to 999");
    }
}
