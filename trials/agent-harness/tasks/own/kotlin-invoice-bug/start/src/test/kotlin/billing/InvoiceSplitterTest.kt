package billing

import org.assertj.core.api.Assertions.assertThat
import org.junit.jupiter.api.Test

class InvoiceSplitterTest {
    private fun split(amount: String, vararg weights: Int): List<Long> =
        InvoiceSplitter(weights.mapIndexed { i, w -> CostCentre("C$i", w) })
            .split(Invoice("R1", listOf(InvoiceLine("x", Money.of(amount))))).map { it.amount.cents }

    @Test
    fun `halves are even`() {
        assertThat(split("10.00", 1, 1)).containsExactly(500L, 500L)
    }

    @Test
    fun `three parts add up`() {
        assertThat(split("100.00", 1, 1, 1)).containsExactly(3334L, 3333L, 3333L)
    }

    @Test
    fun `a centre without weight gets nothing`() {
        assertThat(split("1.00", 1, 0, 1)).containsExactly(50L, 50L)
    }
}
