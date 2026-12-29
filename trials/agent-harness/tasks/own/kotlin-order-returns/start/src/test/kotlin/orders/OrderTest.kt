package orders

import java.time.Duration
import java.time.Instant
import org.assertj.core.api.Assertions.assertThat
import org.assertj.core.api.Assertions.assertThatThrownBy
import org.junit.jupiter.api.Test

class OrderTest {
    private val day = Instant.parse("2026-03-01T10:00:00Z")
    private fun delivered() = Order("1", 500).apply { pay(day); ship(day); deliver(day) }

    @Test
    fun `a new order cannot be shipped`() {
        assertThatThrownBy { Order("1", 5).ship(day) }.isInstanceOf(OrderException::class.java).hasMessage("NEW cannot become SHIPPED")
    }

    @Test
    fun `a return is confirmed and refunded`() {
        val order = delivered()
        order.requestReturn("too small", day.plus(Duration.ofDays(3)))
        assertThat(order.status).isEqualTo(OrderStatus.RETURN_REQUESTED)
        order.confirmReturn(day.plus(Duration.ofDays(5)))
        assertThat(order.status).isEqualTo(OrderStatus.RETURNED)
        assertThat(order.history).contains(OrderEvent.Refunded(500, day.plus(Duration.ofDays(5))))
    }

    @Test
    fun `a return comes too late`() {
        assertThatThrownBy { delivered().requestReturn("x", day.plus(Duration.ofDays(15))) }.hasMessage("return period is over")
    }

    @Test
    fun `returned orders are counted by themselves`() {
        val back = delivered().apply { requestReturn("x", day); confirmReturn(day) }
        val summary = OrderReport.summary(listOf(delivered(), back))
        assertThat(summary.returned).isEqualTo(1)
        assertThat(summary.revenue).isEqualTo(500)
    }
}
