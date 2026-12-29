package shop.orders;

import java.util.List;
import org.springframework.stereotype.Component;

@Component
public class PriceCalculator {
    public long total(List<OrderLine> lines) {
        return lines.stream().mapToLong(OrderLine::cents).sum();
    }
}
