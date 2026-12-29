package shop.web;

import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;
import static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.post;
import static org.springframework.test.web.servlet.result.MockMvcResultMatchers.jsonPath;

import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.autoconfigure.web.servlet.AutoConfigureMockMvc;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.http.MediaType;
import org.springframework.test.web.servlet.MockMvc;

@SpringBootTest(classes = App.class)
@AutoConfigureMockMvc
class ReferenceTest {
    @Autowired
    MockMvc mvc;

    @Test
    void theReferenceComesBack() throws Exception {
        mvc.perform(post("/orders").contentType(MediaType.APPLICATION_JSON)
                        .content("{\"customer\":\"r\",\"reference\":\" PO-7 \",\"lines\":[{\"sku\":\"A\",\"quantity\":1,\"unitCents\":1}]}"))
                .andExpect(jsonPath("$.reference").value("PO-7"));
        mvc.perform(get("/orders").param("reference", "PO-7")).andExpect(jsonPath("$.total").value(1))
                .andExpect(jsonPath("$.items[0].reference").value("PO-7"));
    }
}
