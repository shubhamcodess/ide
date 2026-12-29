package orders

import java.time.Duration
import java.time.Instant
import org.assertj.core.api.Assertions.assertThat
import org.assertj.core.api.Assertions.assertThatThrownBy
import org.junit.jupiter.api.Test

class OrderMoreTest {
    private val day = Instant.parse("2026-03-01T10:00:00Z")
    private fun delivered() = Order("1", 500).apply { pay(day); ship(day); deliver(day) }

    @Test
    fun `fourteen days are fine, a second more is not`() {
        delivered().requestReturn("x", day.plus(Duration.ofDays(14)))
        assertThatThrownBy { delivered().requestReturn("x", day.plus(Duration.ofDays(14)).plusSeconds(1)) }.hasMessage("return period is over")
    }

    @Test
    fun `a reason is needed`() {
        assertThatThrownBy { delivered().requestReturn("  ", day) }.isInstanceOf(OrderException::class.java).hasMessage("a reason is needed")
    }

    @Test
    fun `not after a rejection`() {
        val order = delivered()
        order.requestReturn("x", day)
        order.rejectReturn(day)
        assertThat(order.status).isEqualTo(OrderStatus.DELIVERED)
        assertThatThrownBy { order.requestReturn("x", day) }.isInstanceOf(OrderException::class.java).hasMessage("return was rejected before")
        assertThat(order.history).hasSize(5)
    }

    @Test
    fun `only from the right status`() {
        val paid = Order("1", 5).apply { pay(day) }
        assertThatThrownBy { paid.requestReturn("x", day) }.isInstanceOf(OrderException::class.java)
        assertThatThrownBy { paid.confirmReturn(day) }.isInstanceOf(OrderException::class.java)
        assertThatThrownBy { paid.rejectReturn(day) }.isInstanceOf(OrderException::class.java)
        assertThat(paid.status).isEqualTo(OrderStatus.PAID)
        assertThat(paid.history).hasSize(1)
        val shipped = Order("1", 5).apply { pay(day); ship(day) }
        assertThatThrownBy { shipped.rejectReturn(day) }.isInstanceOf(OrderException::class.java)
    }

    @Test
    fun `a requested return still counts as revenue`() {
        val summary = OrderReport.summary(listOf(delivered().apply { requestReturn("x", day) }))
        assertThat(summary.revenue).isEqualTo(500)
        assertThat(summary.returned).isEqualTo(0)
    }
}
